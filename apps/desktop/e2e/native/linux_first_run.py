"""Check a first-run ArkTS import in an existing, isolated Linux desktop.

  /usr/bin/python3 -I -B linux_first_run.py PID /path/to/export/manifest.json

Run as the unprivileged owner on the supervisor's private Xvfb / D-Bus display.
Use a fresh authorized window on the published overview. Keep the original
manifest.json, policy.json and initial.json together, separate from the host's
installation. This probe never starts the service, requests replay or touches
the source checkout. No WebView injection or direct service queries.
"""
import argparse
from base64 import b64encode
from hashlib import sha256
import importlib.util
import json
import os
from pathlib import Path
import re
import select
import sys
import time


def sibling(name):
    spec = importlib.util.spec_from_file_location(name, Path(__file__).with_name(name + ".py"))
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


calls = sibling("linux_calls")
keyboard = sibling("linux_keyboard")
ui = calls.ui
QUERY = "resolve"
# Independent byte oracle from crates/daemon/tests/first_run/cross.rs. In
# particular, match the use in the function, not the earlier import token.
APP = (b"import { lookup } from './api'\n\nexport function resolve(id: number): number {\n"
       b"  return lookup(id);\n}\n")
LIB = b"export function lookup(id: number): number {\n  return id;\n}\n"
SOURCE = b"lookup"
OFFSET = APP.index(b"lookup(id)")
TAB = 0xff09


class Rejected(Exception):
    """Only fixed diagnostic codes are reported."""


def require(condition, code):
    if not condition:
        raise Rejected(code)


def unique(pairs):
    result = dict(pairs)
    require(len(result) == len(pairs), "duplicate_json_key")
    return result


def declaration_labels(slot, path, body):
    """Expected compact and legacy prefixes for the fixed resolve fixtures."""
    start = body.index(b"resolve(")
    end = start + len(QUERY.encode("ascii"))
    repository = "主仓库" if slot is None else "依赖仓库"
    short = f"{repository} · {path} · {start}–{end} · 声明"

    def key(parts):
        return json.dumps(parts, separators=(",", ":"))

    file_id = key([slot, list(path.encode("utf-8"))])
    blob = key([sha256(body).hexdigest()])
    occurrence = key(["1", str(start), str(end), "decl", "0"])
    return short, key([file_id, blob, occurrence]) + " · occurrence"


def load_manifest(path):
    raw = path.read_bytes()
    require(len(raw) <= 16384, "manifest_size")
    m = json.loads(raw, object_pairs_hook=unique)
    fixed = dict(schema="triai-first-run/1", workspace="w", release="first", repository="app",
                 dependency="lib", slot="api", app_sha256=sha256(APP).hexdigest(),
                 lib_sha256=sha256(LIB).hexdigest(), offset=str(OFFSET), length=str(len(SOURCE)))
    require(isinstance(m, dict) and all(m.get(k) == v for k, v in fixed.items()), "different_fixture")
    for field in ("app_commit", "lib_commit"):
        require(re.fullmatch(r"[0-9a-f]{40}(?:[0-9a-f]{24})?", m[field]), "invalid_commit")
    for field in ("caller", "target", "site", "callee"):
        require(re.fullmatch(r"(?:0|[1-9][0-9]*)", m[field]), "invalid_identity")
    args = [int(m[k]) for k in ("target", "site", "callee")]
    identity = json.dumps([m["workspace"], m["release"], "R18", args], separators=(",", ":"))
    require(sha256(identity.encode()).hexdigest() == m["honey_id"], "incorrect_honey")
    initial = path.with_name("initial.json").read_bytes()
    policy = path.with_name("policy.json").read_bytes()
    require(sha256(initial).hexdigest() == m["package_sha256"]
            and sha256(policy).hexdigest() == m["policy_sha256"], "changed_export")
    rules = json.loads(policy, object_pairs_hook=unique)
    require(rules["workspace"] == m["workspace"] and rules["replay"] is False and
            rules["approved"] == {m["release"]: m["package_sha256"]}, "policy_mismatch")
    package = json.loads(initial, object_pairs_hook=unique)
    require(package["release"] == m["release"], "package_release")
    # Reconstruct the source anchors independently of the UI and its IDs.
    # Neither a same-name import nor the definition in the other repository
    # is the authorized six-byte token at the application call site.
    def anchor(body, marker, token, field, relation="rangeAt"):
        start = body.index(marker)
        objects = [key for key, encoded in package["objects"] if encoded == b64encode(body).decode()]
        require(len(objects) == 1, "archive_identity")
        hits = [row[0] for (table, row), obj, lo, hi, _ in package["sources"]
                if table == relation and obj == objects[0] and lo == start and hi == start + len(token)]
        require(hits == [int(m[field])], "archive_anchor")

    anchor(APP, b"resolve(id:", b"resolve", "caller")
    anchor(APP, b"lookup(id)", b"lookup(id)", "site")
    anchor(APP, b"lookup(id)", SOURCE, "site", "calleeName")
    anchor(LIB, b"lookup(id:", SOURCE, "callee")
    require([row[0] for table, row in package["rows"] if table == "validTarget"] == [args[0]],
            "target_identity")
    labels = [label for entity, kind, label in package["dictionary"]
              if entity == int(m["caller"]) and kind == "occurrence"]
    _, legacy = declaration_labels(None, "main.ets", APP)
    require(labels == [legacy.removesuffix(" · occurrence")], "caller_identity")
    return m, labels[0], sha256(raw).hexdigest()


def window_for(pid, atspi):
    frames = []
    for app in ui.children(atspi.get_desktop(0)):
        for node in ui.children(app):
            if node.get_role() == atspi.Role.FRAME and node.get_state_set().contains(atspi.StateType.SHOWING):
                require(app.get_process_id() == pid and not frames, "not_single_supervised_window")
                frames.append(node)
    return frames[0] if frames else None


def controls(frame, atspi, *, rows=None):
    buttons, entries, regions, lines = {}, [], [], set()
    pending = [(frame, None)]
    for _ in range(1024):
        if not pending:
            break
        node, row = pending.pop()
        role = node.get_role()
        if rows is not None and role == atspi.Role.LIST_ITEM:
            row = (set(), [])
            rows.append(row)
        name = (node.get_name() or "").strip()
        text = node.get_text_iface()
        value = (atspi.Text.get_text(text, 0, -1) or "") if text else ""
        if role == atspi.Role.PUSH_BUTTON:
            buttons.setdefault(name, []).append(node)
            if row is not None:
                row[1].append(name)
        if text and (name == "检索内容" or name.startswith("检索内容 ")):
            entries.append((node, value))
        if name == "调用原文":
            regions.append(node)
        for raw in (name, value):
            require(not any(err in raw for err in ui.ERRORS + calls.DENIED), "host_error")
            for line in raw.replace("\ufffc", "\n").splitlines():
                line = line.strip().replace("\u00a0", " ")
                if role == atspi.Role.LIST_ITEM and line.startswith("仓库 · "):
                    continue
                lines.add(line)
                if row is not None:
                    row[0].add(line)
        require(node.get_child_count() <= 128, "oversized_node")
        pending.extend((child, row) for child in ui.children(node))
    require(not pending and len(regions) <= 1, "ambiguous_tree")
    require(not any(n.startswith(("导出", "离线回放")) for n in buttons), "unexpected_export")
    return buttons, entries, regions, lines


class FirstRun:
    def __init__(self, manifest, label, keys, alive):
        self.m = m = manifest
        self.keys = keys
        self.alive = alive
        self.step = "overview"
        short, legacy = declaration_labels(None, "main.ets", APP)
        require(label + " · occurrence" == legacy, "caller_identity")
        self.hits = {f"{prefix} · {m['caller']} · 词法" for prefix in (short, legacy)}
        self.selected_hit = None
        self.edge = f"{m['caller']} → {m['callee']} {m['site']}"
        self.rule = f"R18({m['target']}, {m['site']}, {m['callee']})"
        self.honey = "查看蜜 " + m["honey_id"]
        self.span = None

    def advance(self, frame, atspi):
        m = self.m
        if self.step in ("overview", "return"):
            if not ui.overview(frame, atspi, m["workspace"], m["release"]):
                return False
            if self.step == "return":
                return True
        buttons, entries, regions, lines = controls(frame, atspi)
        self.alive()

        def click(name, next_step):
            found = buttons.get(name, [])
            if not found:
                return
            require(len(found) == 1, "ambiguous_control")
            if found[0].get_state_set().contains(atspi.StateType.ENABLED):
                self.alive()
                self.step = next_step
                ui.SearchFlow.click(atspi, found[0])

        ids = [name for name in buttons if name.startswith("查看蜜 ")]
        require(not ids or ids == [self.honey], "different_honey")
        if self.step not in ("source", "closed"):
            require(not regions and "收起原文" not in buttons and
                    not any(line.startswith("字节偏移 · ") for line in lines), "premature_source")
        hit = False
        if self.step in ("results", "back_search") and f"词法候选 · {QUERY}" in lines:
            matches = {line for line in lines if line.endswith(" · 词法")}
            if matches:
                require(len(matches) == 1 and matches <= self.hits, "different_caller")
                label = next(iter(matches))
                require(self.selected_hit in (None, label), "changed_search_result")
                self.selected_hit = label
                hit = True
        edge = self.edge in lines and f"实体 {m['caller']} · 发布 {m['release']}" in lines
        if self.step == "overview":
            if f"构建目标 · {m['target']}" in lines:
                click("搜索代码", "input")
        elif self.step == "input" and len(entries) == 1 and "精确搜索" in buttons:
            node, value = entries[0]
            require(not value, "nonempty_query")
            self.step = "mode"
            ui.SearchFlow.type_query(atspi, node, QUERY)
        elif self.step == "mode" and len(entries) == 1 and entries[0][1] == QUERY:
            # The real search form's next tab stop is the native <select>.
            # Its first two choices are 精确 and 词法. Check the resulting submit
            # label before activating the search; never submit an exact query.
            self.keys.chord(TAB)
            time.sleep(.15)
            self.alive()
            self.keys.chord(keyboard.DOWN)
            self.step = "submit"
        elif self.step == "submit" and len(entries) == 1 and entries[0][1] == QUERY:
            click("词法搜索", "results")
        elif self.step == "results" and hit:
            click("查看调用", "calls")
        elif self.step in ("calls", "back_calls") and edge and ids and "切换为上游调用" in buttons:
            if self.step == "calls":
                click(self.honey, "summary")
            else:
                click("后退", "back_search")
        elif self.step in ("summary", "source", "closed"):
            summary = {f"发布 {m['release']} · 蜜 {m['honey_id']}", "关系成立", self.rule,
                       f"适用范围 · 发布 {m['release']}"}
            if not summary <= lines:
                return False
            repos = {line for line in lines if line.startswith("仓库 · ")}
            offsets = {line for line in lines if line.startswith("字节偏移 · ")}
            if repos != {"仓库 · " + m["repository"]}:
                return False
            if self.step == "summary":
                require(SOURCE.decode() not in lines, "premature_bytes")
                click("查看原文", "source")
            elif self.step == "source" and regions and offsets == {f"字节偏移 · {OFFSET}"}:
                box = regions[0].get_extents(atspi.CoordType.SCREEN)
                win = frame.get_extents(atspi.CoordType.SCREEN)
                if (min(box.width, box.height) <= 0 or box.x >= win.x + win.width or box.y >= win.y + win.height
                        or box.x + box.width <= win.x or box.y + box.height <= win.y):
                    return False
                observed = calls.region_text(regions[0], atspi).encode("utf-8")
                if not observed:
                    return False
                require(observed == SOURCE, "call_site_bytes")
                self.span = dict(repository=m["repository"], offset=OFFSET, length=len(observed),
                                 sha256=sha256(observed).hexdigest())
                click("收起原文", "closed")
            elif (self.step == "closed" and not regions and not offsets and "查看原文" in buttons
                  and "收起原文" not in buttons and SOURCE.decode() not in lines):
                self.span["closed"] = True
                click("后退", "back_calls")
        elif self.step == "back_search" and hit and "查看调用" in buttons:
            click("后退", "return")
        return False


def observe(pid, manifest):
    require(sys.platform == "linux" and pid > 1 and os.geteuid() != 0
            and os.environ.get("DISPLAY", "").startswith(":")
            and os.environ.get("DBUS_SESSION_BUS_ADDRESS"), "private_session_required")
    m, label, digest = load_manifest(manifest)
    import gi
    gi.require_version("Atspi", "2.0")
    from gi.repository import Atspi, GLib
    require(Atspi.init() == 0, "atspi_unavailable")
    descriptor = os.pidfd_open(pid)
    keys = None
    flow = None

    def alive():
        require(not select.select([descriptor], [], [], 0)[0], "original_host_exited")

    try:
        require((Path("/proc") / str(pid)).stat().st_uid == os.geteuid(), "foreign_host")
        context = GLib.MainContext.default()
        keys = keyboard.Keyboard()
        flow = FirstRun(m, label, keys, alive)
        deadline = time.monotonic() + 55
        while time.monotonic() < deadline:
            time.sleep(.2)
            alive()
            for _ in range(128):
                if not context.pending():
                    break
                context.iteration(False)
            try:
                frame = window_for(pid, Atspi)
                if frame is not None and flow.advance(frame, Atspi):
                    alive()
                    require(flow.span and flow.span.get("closed"), "incomplete_route")
                    require(sha256(manifest.read_bytes()).hexdigest() == digest, "changed_manifest")
                    return dict(observer="at-spi", pid=pid, workspace=m["workspace"], release=m["release"],
                                manifest_sha256=digest, package_sha256=m["package_sha256"],
                                query=QUERY, mode="text", caller=m["caller"], callee=m["callee"],
                                site=m["site"], target=m["target"], source=flow.span,
                                summary=dict(honey_id=m["honey_id"], relation="R18", member=True,
                                             args=[m["target"], m["site"], m["callee"]]),
                                returned=["calls", "search", "overview"])
            except GLib.Error:
                continue
        raise Rejected("deadline")
    except Exception:
        print("AT-SPI stage:", flow.step if flow else "startup", file=sys.stderr)
        raise
    finally:
        os.close(descriptor)
        if keys is not None:
            keys.close()


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("pid", type=int)
    parser.add_argument("manifest", type=Path)
    args = parser.parse_args()
    try:
        print(json.dumps(observe(args.pid, args.manifest), sort_keys=True))
    except Rejected as err:
        sys.exit("first_run: " + str(err))
    except Exception as err:
        sys.exit("first_run: " + type(err).__name__)
