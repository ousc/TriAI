"""Read the production WebView accessibility tree. Default mode is read-only.

In the same private, unprivileged, isolated Xvfb / D-Bus session as linux_calls:
  /usr/bin/python3 -I -B visual_audit.py PID --page overview --require-action 搜索代码

Add --navigate to visit the named workspace navigation buttons and finish
on overview. --page and --require-action constrain only the starting page.
This changes navigation history and may initiate page reads, never activates
data actions. JSON on stdout contains only fixed labels, counts and build
metadata. Exit 0 covers the observed accessibility snapshots only,
1 means findings, 2 means no reliable observation. No screenshots or raw dumps.
Navigation also writes a local 0600 /tmp/triai-visual-PID-*.json for review
inside the disposable session. Icon names are design references, not evidence
of painted SVGs. Dispose of the file with the session.
"""
import argparse
from collections import Counter
from hashlib import sha256
import importlib.util
import json
import os
from pathlib import Path
import re
import select
import tempfile
import time
import unicodedata

spec = importlib.util.spec_from_file_location("connected", Path(__file__).with_name("linux_connected.py"))
ui = importlib.util.module_from_spec(spec)
spec.loader.exec_module(ui)

PAGES = {
    "overview": "概览", "repositories": "仓库", "knowledge": "知识库", "search": "搜索",
    "calls": "调用层级", "impact": "影响分析", "compare": "版本差异", "honey": "蜜",
    "review": "审核", "integrations": "集成", "tasks": "任务", "settings": "设置",
}
# Exact matches only. Never log partial names, service data, hashes of source
# fragments, input contents, exception details or unrecognised AT-SPI text.
LABELS = frozenset(PAGES.values()) | {
    "前进", "后退", "搜索代码", "搜索实体", "精确搜索", "词法搜索", "语义搜索", "混合搜索",
    "查看调用", "查找引用", "查看原文", "关闭原文", "查看蜜", "切换为上游调用", "切换为下游调用",
    "检索内容", "检索方式", "重试", "检查首个发布", "追踪写入", "加载更多", "取消读取",
    "命令面板", "打开命令面板", "关闭命令面板", "暂停品牌动画", "播放品牌动画", "管理仓库", "添加仓库",
    "查看任务", "应用周期", "暂停同步", "恢复同步", "立即同步", "取消同步", "周期（秒）",
    "上一页", "下一页", "取消", "刷新", "关闭", "保存", "复制", "减弱动效",
}
CONTROLS = {
    "push-button", "button", "toggle-button", "push-button-menu", "check-box", "radio-button",
    "combo-box", "entry", "password-text", "link", "page-tab", "menu-item", "check-menu-item",
    "radio-menu-item", "slider", "spin-button", "switch",
}
UNTESTED = [
    "navigation", "data_actions", "keyboard", "screen_reader_speech", "component_provenance",
    "icons_and_illustrations", "occlusion", "resize_and_zoom", "animation_and_reduced_motion",
    "offline", "error_recovery", "window_recording",
]
NON_PRODUCTION = re.compile(r"模拟|演示|样本|示例|样例|(?<![a-z0-9])(?:demo|sample|mock|fixture)(?![a-z0-9])", re.I)

# Local review vocabulary only. Do not expand stdout LABELS with this list.
RELATIONS = {"锁定修订", "依赖修订", "比较清单", "主张变化", "差异来源", "文档复核", "已否决提议",
             "任务记录", "状态冲突"}
COPY = LABELS | RELATIONS | {"暂无" + name for name in RELATIONS} | {
    "TriAI", "命令", "运行事件", "运行批次", "发送事件", "精确", "词法", "语义", "混合",
    "暂无变更", "变更不可用", "未选择关系或符号", "工作区标识", "修订", "模块", "依赖", "依据",
    "变更", "变更集", "全部变更", "基线快照", "目标快照", "主张", "变化", "片段", "快照", "提议",
    "状态", "待处理", "完成无结果", "失败", "完成有结果", "撤回", "新增", "依据改变", "未知状态",
    "查看影响", "查看差异", "复核文档", "位置蜜", "收起位置蜜", "继续追踪", "收起原文",
    "Codex", "Claude Code", "Cursor", "接入状态未知", "复制脱敏配置", "MCP · config.toml",
    "MCP · .mcp.json", "MCP · .cursor/mcp.json", "本机阅读偏好", "放大正文", "减少动态效果",
    "连接", "未登记", "当前可查发布", "没有匹配项", "正在读取…", "覆盖范围未知", "仅显示部分结果",
    "本机服务不可用。", "当前授权无法访问此内容。", "连接中断。", "工作区授权已撤销。", "读取失败。",
}
# Values are fixed templates, never replacement strings with captured groups.
TEMPLATES = (
    (r"当前可查发布 · .+", "当前可查发布 · …"),
    (r"工作区 .+ · 发布 .+ · 规则 .+", "工作区 … · 发布 … · 规则 …"),
    (r"工作区 .+ · 规则 .+", "工作区 … · 规则 …"),
    (r"构建目标 · .+", "构建目标 · …"), (r"快照 · .+", "快照 · …"),
    (r"发布 .+ · 只读", "发布 … · 只读"), (r"变更 [0-9]+", "变更 …"),
    (r"查看蜜 [0-9a-f]{64}", "查看蜜 …"),
)
ICON_REFERENCE = {
    "概览": "LayoutDashboard", "仓库": "FolderGit2", "知识库": "BookOpen", "搜索": "Search",
    "调用层级": "ListTree", "影响分析": "Activity", "版本差异": "GitCompare", "蜜": "Droplet",
    "审核": "ClipboardCheck", "集成": "Plug", "任务": "ListChecks", "设置": "Settings2",
    "后退": "ArrowLeft", "前进": "ArrowRight", "命令面板": "Search", "搜索代码": "Search",
    "搜索实体": "Search", "精确搜索": "Search", "词法搜索": "Search", "语义搜索": "Search",
    "混合搜索": "Search", "追踪写入": "MoveRight", "继续追踪": "MoveRight",
    "查看调用": "GitBranch", "查找引用": "FileSearch", "查看蜜 …": "Droplet",
}


def review_label(value):
    if value in COPY:
        return value
    if len(value) <= 512:
        for pattern, template in TEMPLATES:
            if re.fullmatch(pattern, value):
                return template
    return None


class Review:
    """Project only allowlisted copy and control semantics from the same tree."""
    def __init__(self, frame):
        self.frame = frame
        self.text = []
        self.actions = []
        self.redacted = Counter()

    def add(self, node, atspi, role, name, values, control):
        if not control and role not in ("heading", "paragraph", "static", "label", "text",
                                        "status-bar", "alert", "column-header", "table-column-header"):
            return
        states = node.get_state_set()
        box = node.get_extents(atspi.CoordType.SCREEN)
        frame = self.frame
        onscreen = (states.contains(atspi.StateType.SHOWING)
                    and min(box.width, box.height) > 1
                    and box.x < frame.x + frame.width and box.y < frame.y + frame.height
                    and box.x + box.width > frame.x and box.y + box.height > frame.y)
        if control:
            label = review_label(name)
            if name and not label:
                self.redacted[role] += 1
            self.actions.append(dict(
                role=role, label=label, named=bool(name), in_view=onscreen,
                enabled=states.contains(atspi.StateType.ENABLED),
                focusable=states.contains(atspi.StateType.FOCUSABLE),
                focused=states.contains(atspi.StateType.FOCUSED),
                icon_reference=ICON_REFERENCE.get(label)))
        elif onscreen:
            # An object marker can represent an aria-hidden SVG. Do not split
            # mixed content into tokens or record any unknown substring.
            labels = {review_label(value.strip("\ufffc ")) for value in values} - {None}
            if not labels and any(values):
                self.redacted[role] += 1
            for label in sorted(labels):
                self.text.append(dict(role=role, label=label))

    def record(self):
        return dict(visible_text=self.text, controls=self.actions, redacted_by_role=dict(self.redacted))


def save_review(pid, pages):
    # Use exclusive creation even when the same PID has been observed before.
    # No stdout, user-controlled path, raw tree, query, file name or credential.
    try:
        fd, path = tempfile.mkstemp(dir="/tmp", prefix=f"triai-visual-{pid}-", suffix=".json")
        try:
            with os.fdopen(fd, "w", encoding="utf-8") as out:
                json.dump(dict(pid=pid, pages=pages, unobserved=[p for p in PAGES if p not in pages],
                               scope="AT-SPI viewport and accessible labels only", icons_verified=False),
                          out, ensure_ascii=False, indent=2)
        except Exception:
            os.unlink(path)
            raise
    except OSError:
        raise Unavailable("local_review_unavailable") from None


class Unavailable(Exception):
    """Only fixed error codes may cross the observation boundary."""


TRANSIENT = {"stale_node", "changing_tree"}


def child_count(node):
    count = node.get_child_count()
    # libatspi can return -1 for a proxy removed during a WebKit transition.
    # Discard this entire observation. Never treat an error as an empty node.
    if count == -1:
        raise Unavailable("stale_node")
    if not 0 <= count <= 128:
        raise Unavailable("child_limit")
    return count


def bounded(node):
    # A clipped second read could otherwise hide a change from 128 to 129.
    count = child_count(node)
    children = [node.get_child_at_index(i) for i in range(count)]
    if child_count(node) != count or any(child is None for child in children):
        raise Unavailable("changing_tree")
    return children


def nodes(root):
    pending = [root]
    for _ in range(2048):
        if not pending:
            return
        node = pending.pop()
        yield node
        pending.extend(reversed(bounded(node)))
    if pending:
        raise Unavailable("node_limit")


def web_document(frame, atspi):
    docs = []
    for node in nodes(frame):
        if node.get_role() in (atspi.Role.DOCUMENT_WEB, atspi.Role.DOCUMENT_TEXT):
            docs.append(node)
    if len(docs) > 1:
        raise Unavailable("ambiguous_document")
    if docs:
        title = (docs[0].get_name() or "").strip()
        if title == ui.TITLE or (not title and docs[0].get_role() == atspi.Role.DOCUMENT_WEB
                                and (frame.get_name() or "").strip() == ui.TITLE):
            return docs[0]
    return None


def normalized(text):
    return "".join(c for c in unicodedata.normalize("NFC", text)
                   if unicodedata.category(c) not in ("Cf", "Cc")).strip()


def role_key(role):
    # GI enum nicknames differ across libatspi versions. Use the C enum,
    # never a localized string or a web page's aria-roledescription.
    return role.value_name.split("_ROLE_")[-1].lower().replace("_", "-")


def snapshot(doc, atspi, review=None):
    roles, actions, unnamed, private = Counter(), Counter(), Counter(), Counter()
    headings, landmarks, flags = set(), set(), set()
    for node in nodes(doc):
        role = role_key(node.get_role())
        # WebKitGTK reports main as ARTICLE and headings as DOCUMENT_FRAME
        # on some AT-SPI versions. Use the engine's computed semantic roles.
        semantic = node.get_attributes().get("computed-role")
        role = {"main": "landmark", "heading": "heading", "button": "button",
                "paragraph": "paragraph"}.get(semantic, role)
        roles[role] += 1
        name = normalized(node.get_name() or "")
        editable = node.get_state_set().contains(atspi.StateType.EDITABLE)
        control = role in CONTROLS or (editable and role in ("text", "paragraph"))
        if control:
            if not name:
                unnamed[role] += 1
            elif name in LABELS:
                actions[name] += 1
            else:
                private[role] += 1

        values = [name]
        # Inputs contain user data, not application copy. Never query their
        # text, password fields, or the full document's concatenated text.
        if not editable and role in ("heading", "paragraph", "static", "label", "text", "status-bar", "alert"):
            iface = node.get_text_iface()
            if iface:
                if atspi.Text.get_character_count(iface) > 65536:
                    raise Unavailable("text_limit")
                values.append(normalized(atspi.Text.get_text(iface, 0, -1) or ""))
        if review is not None:
            review.add(node, atspi, role, name, values, control)
        for value in values:
            if NON_PRODUCTION.search(unicodedata.normalize("NFKC", value)):
                flags.add("non_production_copy")
            if role == "heading" and value in PAGES.values():
                headings.add(value)
            if role == "landmark" and value in PAGES.values():
                landmarks.add(value)

    # Navigation buttons expose all twelve labels even when their destinations
    # have never been opened. Identify the current page from the main landmark
    # or the first-level page heading, never from those buttons.
    if len(landmarks) == 1 and (not headings or landmarks <= headings):
        title = next(iter(landmarks))
    elif not landmarks and len(headings) == 1:
        title = next(iter(headings))
    else:
        return None
    page = next(key for key, label in PAGES.items() if label == title)
    if unnamed:
        flags.add("unnamed_controls")
    if not actions:
        flags.add("no_recognised_actions")
    return dict(page=page, title=title, role_counts=dict(roles), action_names=dict(actions),
                redacted_names_by_role=dict(private), unnamed_by_role=dict(unnamed),
                findings=sorted(flags))


def navigation_button(doc, atspi, page):
    # Fail closed if WebKit cannot identify the navigation landmark. The same
    # label in the command palette, a result row or a modal is not a target.
    regions = []
    for node in nodes(doc):
        if node.get_name() != "工作区功能":
            continue
        if (node.get_attributes().get("computed-role") == "navigation"
                or role_key(node.get_role()) == "landmark"):
            regions.append(node)
    if len(regions) != 1:
        raise Unavailable("navigation_missing" if not regions else "navigation_ambiguous")
    buttons = [node for node in nodes(regions[0])
               if node.get_name() == PAGES[page] and (
                   node.get_role() == atspi.Role.PUSH_BUTTON
                   or node.get_attributes().get("computed-role") == "button")]
    if len(buttons) != 1:
        raise Unavailable("button_missing" if not buttons else "button_ambiguous")
    button = buttons[0]
    if not button.get_state_set().contains(atspi.StateType.ENABLED):
        raise Unavailable("button_disabled")
    return button


def document(pid, atspi):
    frames = [frame for app in bounded(atspi.get_desktop(0))
              if app.get_process_id() == pid for frame in bounded(app)
              if frame.get_role() == atspi.Role.FRAME
              and frame.get_state_set().contains(atspi.StateType.SHOWING)]
    if len(frames) > 1:
        raise Unavailable("ambiguous_frame")
    if not frames:
        return None, None
    return frames[0], web_document(frames[0], atspi)


def pump(glib):
    context = glib.MainContext.default()
    for _ in range(128):
        if not context.pending():
            break
        context.iteration(False)


def stable_page(pid, alive, atspi, glib, required=(), destination=None, reviews=None):
    deadline = time.monotonic() + (8 if destination else 25)
    previous = None
    last_error = None
    while time.monotonic() < deadline:
        alive()
        pump(glib)
        try:
            frame, doc = document(pid, atspi)
            review = None
            if reviews is not None and doc is not None:
                review = Review(frame.get_extents(atspi.CoordType.SCREEN))
                current = snapshot(doc, atspi, review)
            else:
                current = snapshot(doc, atspi) if doc is not None else None
            if (current and current == previous
                    and (not destination or current["page"] == destination)
                    and all(label in current["action_names"] for label in required)):
                rect = frame.get_extents(atspi.CoordType.SCREEN)
                if rect.width <= 0 or rect.height <= 0:
                    raise Unavailable("empty_frame")
                alive()
                if review is not None:
                    reviews[current["page"]] = review.record()
                return dict(frame_size=[rect.width, rect.height], **current)
            previous = current
            last_error = None
        except glib.Error:
            previous = None
            last_error = "accessibility_tree_changed"
        except Unavailable as err:
            if str(err) not in TRANSIENT:
                raise
            previous = None
            last_error = str(err)
        time.sleep(.25)
    if last_error:
        raise Unavailable(last_error)
    raise Unavailable("destination_not_confirmed" if destination else "no_stable_triai_page")


def navigation_target(pid, alive, atspi, glib, page):
    # Reacquire the document and button from the original process each time.
    # Never retry an activation: a failed reply may follow a successful click.
    deadline = time.monotonic() + 2
    for attempt in range(5):
        alive()
        pump(glib)
        try:
            _, doc = document(pid, atspi)
            if doc is None:
                raise Unavailable("no_document")
            return navigation_button(doc, atspi, page)
        except glib.Error:
            code = "accessibility_tree_changed"
        except Unavailable as err:
            code = str(err)
            if code not in TRANSIENT:
                raise
        if attempt == 4 or time.monotonic() + .25 >= deadline:
            raise Unavailable(code)
        time.sleep(.25)


def visit_pages(pid, alive, atspi, glib, reviews=None):
    pages, visited, failures = {}, [], []
    # Include overview as the final activation even when it was the initial
    # snapshot. Returning successfully requires a fresh title observation.
    for page in [p for p in PAGES if p != "overview"] + ["overview"]:
        alive()
        try:
            button = navigation_target(pid, alive, atspi, glib, page)
            alive()
            try:
                ui.SearchFlow.click(atspi, button)
            except RuntimeError:
                raise Unavailable("activation_failed") from None
            current = stable_page(pid, alive, atspi, glib, destination=page, reviews=reviews)
            visited.append(page)
            pages[page] = dict(status="findings" if current["findings"] else "snapshot_only", **current)
            if current["findings"]:
                failures.append(page)
        except (Unavailable, glib.Error) as err:
            alive()
            code = str(err) if isinstance(err, Unavailable) else "accessibility_tree_changed"
            pages[page] = dict(status="unobserved", error=code)
    alive()
    missed = [page for page in PAGES if page not in visited]
    return dict(pages=pages, visited=visited, unobserved_pages=missed,
                pages_with_findings=failures, returned_to_overview="overview" in visited,
                untested=[name for name in UNTESTED if missed or name != "navigation"])


def observe(pid, expected=None, required=(), navigate=False):
    if pid <= 1 or os.geteuid() == 0 or not all(os.environ.get(k) for k in ("DISPLAY", "DBUS_SESSION_BUS_ADDRESS")):
        raise Unavailable("private_user_session_required")
    import gi
    gi.require_version("Atspi", "2.0")
    from gi.repository import Atspi, GLib
    if Atspi.init() != 0:
        raise Unavailable("atspi_unavailable")
    descriptor = os.pidfd_open(pid)
    try:
        target = select.poll()
        target.register(descriptor, select.POLLIN)
        proc = Path("/proc") / str(pid)
        if proc.stat().st_uid != os.geteuid():
            raise Unavailable("foreign_process")
        exe = proc / "exe"
        with exe.open("rb") as binary:
            identity = os.fstat(binary.fileno())
            digest = sha256()
            for block in iter(lambda: binary.read(1024 * 1024), b""):
                digest.update(block)

        def alive():
            if target.poll(0) or not os.path.samestat(identity, exe.stat()):
                raise Unavailable("host_changed")

        current = stable_page(pid, alive, Atspi, GLib, required)
        if expected and current["page"] != expected:
            current["findings"].append("unexpected_page")
        report = dict(pid=pid, binary_sha256=digest.hexdigest(), missing_actions=[],
                      unobserved_pages=[p for p in PAGES if p != current["page"]], **current)
        if navigate and "unexpected_page" not in current["findings"]:
            reviews = {}
            report.update(visit_pages(pid, alive, Atspi, GLib, reviews))
            save_review(pid, reviews)
            if report["unobserved_pages"]:
                report["findings"].append("navigation_incomplete")
            if report["pages_with_findings"]:
                report["findings"].append("page_findings")
        return report
    finally:
        os.close(descriptor)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("pid", type=int)
    parser.add_argument("--page", choices=PAGES)
    parser.add_argument("--require-action", action="append", default=[], choices=sorted(LABELS))
    parser.add_argument("--navigate", action="store_true", help="visit workspace pages and return to overview")
    args = parser.parse_args()
    report = dict(observer="at-spi", read_only=not args.navigate, full_acceptance=False,
                  untested=UNTESTED, unobserved_pages=list(PAGES))
    try:
        report.update(observe(args.pid, args.page, args.require_action, args.navigate))
        code = int(bool(report["findings"]))
        report["status"] = "findings" if code else "snapshot_only"
    except Unavailable as err:
        report.update(status="unobserved", error=str(err))
        code = 2
    except Exception:
        report.update(status="unobserved", error="observer_failure")
        code = 2
    print(json.dumps(report, ensure_ascii=False, sort_keys=True))
    return code


if __name__ == "__main__":
    raise SystemExit(main())
