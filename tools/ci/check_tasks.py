"""Validate editable Markdown cards and reproduce the boards without third-party packages."""

import argparse
import json
import re
from html import escape
from graphlib import TopologicalSorter
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
DOC = ROOT / "docs/tasklist"
BASE = {"01", "03", "06", "08"}
RELEASE = {"25", "27", "28"}
CARD_ID = r"[0-9]{2}\.[0-9]{2,3}"


def require(ok, message):
    if not ok:
        raise SystemExit(message)


def closure(graph):
    seen = {}
    for key in TopologicalSorter(graph).static_order():
        seen[key] = set(graph[key]).union(*(seen[p] for p in graph[key]))
    return seen


def widest(graph):
    """Dilworth via maximum bipartite matching on strict precedence."""
    edges = closure(graph)
    right = {}

    def augment(k, visited):
        for p in sorted(edges[k]):
            if p not in visited:
                visited.add(p)
                if p not in right or augment(right[p], visited):
                    right[p] = k
                    return True
        return False

    for k in sorted(edges):
        augment(k, set())
    left = set(edges) - set(right.values())
    todo = list(left)
    while todo:
        for p in edges[todo.pop()]:
            if p in right and right[p] not in left:
                left.add(right[p])
                todo.append(right[p])
    group = left - set().union(*(edges[p] for p in left))
    require(len(group) == len(graph) - len(right), "Failed antichain check")
    return sorted(group)


def field(text, name):
    matches = re.findall("^" + name + "　(.+)$", text, re.MULTILINE)
    require(len(matches) == 1, f"Missing or duplicate {name}: {text[:42]}")
    return matches[0]


def main(write=False):
    milestones = {
        p.name[:2]: p
        for p in sorted(DOC.glob("[0-2][0-9]-*.md"))
        if not p.name.startswith("00")
    }
    require(list(milestones) == [f"{n:02}" for n in range(1, 29)], "Milestone mismatch")
    paths = {k: milestones[k] for k in sorted(BASE)}
    for p in sorted(DOC.glob("*.*.md")):
        require(
            re.fullmatch(CARD_ID, p.stem)
            and p.stem[:2] in milestones.keys() - BASE,
            p,
        )
        paths[p.stem] = p
    names, dev, kinds, states, notes, mapping = {}, {}, {}, {}, {}, {}
    for key, path in sorted(paths.items()):
        text = path.read_text(encoding="utf8")
        require(text.startswith(f"# {key}　"), path)
        names[key] = text.splitlines()[0].split("　", 1)[1]
        status = field(text, "状态")
        states[key] = status.split()[0] if key in BASE else status
        require(states[key] in ("已完成", "待开发", "进行中", "受阻"), path)
        kinds[key] = "开发" if key in BASE else field(text, "类型")
        require(kinds[key] in ("开发", "测试"), f"{key} invalid task kind")
        notes[key] = field(text, "独立交付" if key in BASE else "负责范围").replace(
            "|", "／"
        )
        if key in BASE:
            require(states[key] == "已完成" and "## 验证记录" in text, path)
            dev[key] = {"01": set(), "03": {"01"}, "06": {"03"}, "08": {"03", "06"}}[
                key
            ]
            continue
        for h in ["目标", "当前依据", "实施步骤", "验收", "验证记录"]:
            require(re.search("^## " + h + r"\n\n\S", text, re.MULTILINE), f"{key} {h}")

        value = field(text, "开发前置")
        ids = [] if value == "无" else value.split()
        require(
            len(ids) == len(set(ids)) and set(ids) <= paths.keys(),
            f"{key} dependencies {ids}",
        )
        dev[key] = set(ids)
        for item in field(text, "覆盖标识").split() if "覆盖标识　" in text else []:
            if item != "无":
                require(item not in mapping, f"{item} duplicate")
                mapping[item] = key
        require(
            field(text, "进度") == ("1/1" if states[key] == "已完成" else "0/1"),
            f"{key} progress/state mismatch",
        )
        if states[key] in ("已完成", "受阻"):
            require(field(text, "实测") != "待验", f"{key} missing evidence")
    finished = {k for k in states if states[k] == "已完成"}
    ancestors = closure(dev)
    tests = {k for k in kinds if kinds[k] == "测试"}
    for k in paths:
        if kinds[k] == "开发" and k[:2] not in RELEASE:
            blocked = ancestors[k] & tests
            require(not blocked, f"{k} development depends on tests: {sorted(blocked)}")

    def link(k, label=None):
        return f"[{label or k}]({paths[k].relative_to(DOC)})"

    def links(keys):
        return " ".join(link(k) for k in sorted(keys)) or "—"

    def save(name, lines):
        target = DOC / name
        content = "\n".join(lines).rstrip() + "\n"
        if write:
            target.write_text(content, encoding="utf8")
        else:
            require(
                target.read_text(encoding="utf8") == content,
                f"{name} stale. Run python3 tools/ci/check_tasks.py --write",
            )

    # Prerequisites control the queue, never rewrite recorded work on rollback.
    ready = sorted(k for k in paths if states[k] == "待开发" and dev[k] <= finished)
    active = paths.keys() - BASE
    order = [
        "# 任务依赖与顺序",
        "",
        "[总览](index.html) · [规范覆盖](coverage.md) · [验证缺口](verification-gaps.md)",
        "",
        "待开发任务的直接前置全部完成后即可领取。前置任务重新打开时，下游保留已有进度。开发与测试分别记账，每项完成计 1。受阻项写明原因。层号表示最长依赖链深度。",
        "",
        "## 当前可领任务",
        "",
        f"{len(ready)} 项可领取。外部权限与平台资源见验证缺口。",
        "",
        "| 编号 | 类型 | 交付 | 直接依赖此项的任务数 | 负责范围 |",
        "|---|---|---|---:|---|",
    ]
    fanout = {k: sum(k in ds for ds in dev.values()) for k in paths}
    for k in sorted(ready, key=lambda k: (-fanout[k], k)):
        order.append(f"| {link(k)} | {kinds[k]} | {names[k]} | {fanout[k]} | {notes[k]} |")
    order += [
        "",
        "## 并行协作",
        "",
        "每张卡独立分支或工作树。接口维护者合并共享类型和样本，消费者按固定输入并行开发。Cargo 与 pnpm 锁文件、模块注册、路由和工作流入口分别由工作区、桌面、CI 维护者串行合并。合并后复测受影响的功能。",
        "",
        "下列上限通过依赖传递闭包的最大匹配计算，给出一组可复查的互不依赖任务。仅按卡间依赖计算，未计人手、机器、签名权限、同一模块写入冲突。理论最大集合与当前可领队列可能不同。",
    ]
    group = widest({k: dev[k] & active for k in sorted(active)})
    order += [
        "",
        "## 开发顺序",
        "",
        f"最大互不依赖集合共 {len(group)} 项。",
        "",
        links(group),
        "",
        "| 层 | 任务 |",
        "|---|---|",
    ]
    levels = {}
    for k in ancestors:
        if k in active:
            levels[k] = 1 + max((levels[p] for p in dev[k] & active), default=0)
    for level in sorted(set(levels.values())):
        order.append(f"| {level} | {links(k for k in levels if levels[k] == level)} |")
    print("开发", len(group), "depth", max(levels.values()))

    def node(k):
        return "T" + k.replace(".", "")

    def diagram(items, edges):
        lines = ["```mermaid", "flowchart LR" if len(items) <= 8 else "flowchart TB"]
        nodes = set(items) | {p for p, _ in edges}
        for k in sorted(nodes):
            label = k + (" 测试" if k in tests else "")
            text = label if k not in items else label + " " + names[k]
            lines.append(f'  {node(k)}["{text}"]')
        for p, k in sorted(edges):
            lines.append(f"  {node(p)} --> {node(k)}")
        lines.extend(
            [
                "  classDef ready fill:#fff1cf,stroke:#b97d16,color:#142342",
                "  classDef external fill:#e9eef5,stroke:#8293ac,color:#243652",
            ]
        )
        for k in sorted(nodes):
            if k not in items or k in BASE:
                lines.append(f"  class {node(k)} external")
            elif k in ready:
                lines.append(f"  class {node(k)} ready")
        return lines + ["```", "", "定位　" + links(nodes), ""]

    # Project transitive precedence onto key deliveries, removing redundant edges.
    focus = {
        "01",
        "03",
        "06",
        "08",
        "05.01",
        "07.02",
        "09.02",
        "14.02",
        "15.02",
        "16.02",
        "17.02",
        "18.02",
        "19.02",
        "19.03",
        "20.02",
        "21.02",
        "22.02",
        "23.02",
        "24.02",
        "25.02",
        "26.02",
        "27.02",
        "28.01",
    }
    outline = []
    for k in sorted(focus):
        parents = ancestors[k] & focus
        nearest = parents - set().union(*(ancestors[p] for p in parents))
        outline.extend((p, k) for p in nearest)
    charts = [
        "## 依赖图",
        "",
        "箭头从前置指向使用方。测试任务单独标注。金色为当前可领，灰色为基线或图外输入。",
        "",
        "### 交付主线",
        "",
        "仅显示关键交付之间的先后关系，中间步骤已折叠。下方分图保留所有直接依赖。",
        "",
    ]
    charts += diagram(focus, outline)
    charts += [
        "### 分项依赖",
        "",
        "按目标编号分组。图下编号可跳到相应任务。",
        "",
        " · ".join(f"[{k}](#g{k})" for k in milestones if k not in BASE),
        "",
    ]
    drawn = set()
    for m, p in milestones.items():
        title = p.read_text(encoding="utf8").splitlines()[0][5:]
        group = sorted(k for k in active if k[:2] == m)
        if not group:
            continue
        charts += [
            f'<a id="g{m}"></a>',
            "",
            f"#### {m}　{title}",
            "",
            "[里程碑](" + p.name + ") · [返回主线](#graph)",
            "",
        ]
        charts += [
            f"<details><summary>展开 {len(group)} 项任务的直接依赖</summary>",
            "",
        ]
        batches = []
        for k in group:
            if (
                not batches
                or len(batches[-1]) >= 8
                or sum(len(dev[x]) for x in batches[-1]) + len(dev[k]) > 22
            ):
                batches.append([])
            batches[-1].append(k)
        for batch in batches:
            incoming = [(p, k) for k in batch for p in dev[k]]
            drawn.update(incoming)
            charts += diagram(batch, incoming)
        charts += ["</details>", ""]
    require(drawn == {(p, k) for k in active for p in dev[k]}, "Missing diagram edge")
    save(
        "implementation-order.md",
        [
            order[0],
            "",
            "[依赖图](#graph) · [当前可领](#ready) · [任务总览](index.html)",
            "",
            '<a id="graph"></a>',
            "",
        ]
        + charts
        + ["", '<a id="ready"></a>', ""]
        + order[1:],
    )
    print("Direct edges", len(drawn), "diagrams", charts.count("```mermaid"))

    def read(name):
        return (ROOT / name).read_text(encoding="utf8")

    plan = json.loads(read("tools/rules/plan.json"))
    rules = {r["name"]: r for r in plan["rules"]}
    schema = read("spec/schema.md")
    columns = read("lean/model/columns.txt").splitlines()
    tables = {t["name"]: t for t in plan["tables"]}
    titles = dict(
        re.findall(r"^## (R\d+)　(.+)", read("spec/relations.md"), re.MULTILINE)
    )
    aux = set(re.findall(r"^### (\w+)", read("spec/predicates.md"), re.MULTILINE))
    require(
        len(tables) == len(columns) == 162 and len(aux) == 39 and len(titles) == 85,
        "Spec inventory drift",
    )
    require(
        set(mapping) == set(tables) | set(titles) and set(rules) == aux | set(titles),
        "Incomplete coverage",
    )
    require(sum(t["arity"] for t in tables.values()) == 425, "Column mismatch")
    coverage = [
        "# 规范覆盖",
        "",
        "[总览](index.html) · [输入签名](#输入签名) · [辅助谓词](#辅助谓词)",
        "",
        "按规则计划与规范逐项列出负责卡。每个编号表示验收责任，执行结果见[验证日志](verification-log.md)。",
        "",
        f"输入校验 {link('06')} · 物理映射 {link('07.03')} · 列位审计 {link('14.83')} · 求值计划 {link('08')} · 全量差分 {link('14.02')} · 增量验证 {link('15.02')} · 蜜回放 {link('16.02')}。",
        "",
        "## 知识关系",
        "",
        "| 关系 | 主责实现 | 读取表数 | 生产方契约测试 |",
        "|---|---|---:|---|",
    ]
    for k, title in titles.items():
        reads = set(rules[k]["reads"])
        require(
            reads == {t for t in tables if k in tables[t]["readers"]},
            "Inconsistent reverse mapping " + k,
        )
        coverage.append(
            f"| [{k}](../../spec/relations.md#{k}) {title} | {link(mapping[k])} | {len(reads)} | {links({mapping[t] for t in reads})} |"
        )
    coverage += [
        "",
        "## 输入签名",
        "",
        "| 表与有序列 | 生产方契约测试 | 读取关系 |",
        "|---|---|---|",
    ]
    require({c.split("(")[0] for c in columns} == set(tables), "Signature mismatch")
    for c in columns:
        t = c.split("(")[0]
        require(f"`{c}`" in schema and c.count(",") + 1 == tables[t]["arity"], c)
        readers = " ".join(tables[t]["readers"]) or "仅外围校验"
        coverage.append(
            f"| [`{c}`](../../spec/schema.md#{t}) | {link(mapping[t])} | {readers} |"
        )
    coverage += [
        "",
        "## 辅助谓词",
        "",
        f"按执行计划展开调用。专用算子内部读取另由 {link('14.82')} 审计。",
        "",
        "| 谓词 | 关联实现 |",
        "|---|---|",
    ]

    def calls(node):
        if isinstance(node, list):
            for v in node:
                yield from calls(v)
        if isinstance(node, dict):
            if node.get("op") == "call":
                yield node["name"]
            for v in node.values():
                yield from calls(v)

    used = {}
    for k in titles:
        seen = set()
        pending = [k]
        while pending:
            p = pending.pop()
            if p not in seen:
                seen.add(p)
                pending.extend(calls(rules[p]["body"]))
        for a in seen & aux:
            used.setdefault(a, set()).add(mapping[k])
    for a in sorted(aux):
        coverage.append(
            f"| [{a}](../../spec/predicates.md#{a.lower()}) | {links(used.get(a, {'14.82'}))} |"
        )
    save("coverage.md", coverage)

    # One deterministic projection of the same validated graph used by CI.
    # No filesystem times or wall clock fields in the committed output.
    groups = {}
    for m, p in milestones.items():
        title = p.read_text(encoding="utf8").splitlines()[0][5:].strip()
        require(any(k.startswith(m + ".") for k in active) == (m not in BASE), m)
        groups[m] = {"title": title, "file": p.name}

    def section(source, label):
        block = source.partition("## " + label + "\n")[2].split("\n## ", 1)[0]
        return block.split("\n[验证日志]", 1)[0].strip()

    tasks = []
    for k, path in sorted(paths.items()):
        source = path.read_text(encoding="utf8")
        state = states[k]
        if state == "待开发":
            state = "可开工" if k in ready else "等前置"
        tasks.append(dict(
            id=k, file=path.name, title=names[k], status=state, scope=notes[k],
            kind=kinds[k], dev=sorted(dev[k]),
            acceptance=section(source,"验收"),
            evidence=section(source,"验证记录") if k in BASE else field(source, "实测"),
            goal=section(source, "目标"), steps=section(source,"实施步骤"),
        ))
    # Only the last three runs with a concise, explicitly recorded result.
    # Updating evidence never counts as accepting the associated card.
    recent = []
    log = (DOC / "verification-log.md").read_text(encoding="utf8")
    for entry in reversed(re.split(r"^### ", log, flags=re.M)[1:]):
        title = entry.splitlines()[0].strip()
        summary = re.search(r"^进展　([^\n]+)$", entry, flags=re.M)
        if not summary:
            continue
        refs = list(dict.fromkeys(re.findall(r"(?<![\d.])" + CARD_ID + r"(?![\d.])", entry)))
        recent.append(dict(title=title, summary=summary[1], tasks=[k for k in refs if k in paths]))
        if len(recent) == 3:
            break
    data = dict(groups=groups, tasks=tasks, total=len(active), recent=recent,
                done=len(finished - BASE), ready=len(ready))
    payload = json.dumps(data, ensure_ascii=False, sort_keys=True, separators=(",", ":"))
    import hashlib
    version = hashlib.sha256(payload.encode()).hexdigest()[:16]
    js = f'window.triAIProgress("{version}",{payload});\n'
    template = (DOC / "index.template.html").read_text(encoding="utf8")
    app = (DOC / "progress.js").read_text(encoding="utf8")
    require(template.count("<!-- progress-app -->") == 1, "Missing progress app slot")
    # Render useful progress even in file previews with scripting disabled.
    require(template.count("<!-- progress-static -->") == 1, "Missing static progress slot")
    cards = [t for t in tasks if t["id"] in active]
    lines = []
    for kind in ("开发", "测试"):
        subset = [t for t in cards if t["kind"] == kind]
        done = sum(t["status"] == "已完成" for t in subset)
        lines.append(f'{kind} {done} / {len(subset)}')
    fallback = '<div class="summary"><h2>' + '　·　'.join(lines) + '</h2>'
    for t in cards:
        if t["status"] == "进行中":
            fallback += f'<p><a href="{escape(t["file"])}">{t["id"]}　{escape(t["title"])}</a></p>'
    template = template.replace("<!-- progress-static -->", fallback + '</div>')
    snapshot = payload.replace("<", "\\u003c")
    html = template.replace("<!-- progress-app -->",
        f'<script id="snapshot" type="application/json" data-version="{version}">{snapshot}</script>\n'
        f'<script>\n{app}</script>')
    for filename, content in (("progress-data.js", js), ("index.html", html)):
        target = DOC / filename
        if target.exists() and target.read_text(encoding="utf8") == content:
            continue
        if write:
            import tempfile
            with tempfile.NamedTemporaryFile(mode="w", encoding="utf8", dir=DOC,
                                             delete=False) as out:
                out.write(content)
            tmp = Path(out.name)
            tmp.chmod(0o644)
            tmp.replace(target)
        else:
            require(False, f"{filename} stale. Run python3 tools/ci/check_tasks.py --write")
    require((DOC / "index.html").is_file(), "Missing progress page")
    require("](index.html)" in (DOC / "README.md").read_text(encoding="utf8"),
            "Navigation must link the progress page")
    print("Dashboard", version, "accepted", data["done"])
    print(
        "Cards",
        len(active),
        "ready",
        len(ready),
        "tables",
        len(tables),
        "rules",
        len(titles),
        "predicates",
        len(aux),
    )


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--write", action="store_true")
    main(parser.parse_args().write)
