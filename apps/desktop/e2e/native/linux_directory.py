"""Observe the archived root of the authorized app in the two-repository window.

On the supervisor's private Xvfb and D-Bus session with --directory enabled:
  /usr/bin/python3 -I -B linux_directory.py PID /path/to/export/manifest.json

Start on the published overview. Uses the original first_run export (including
initial.json and policy.json) as the oracle. Does not open files, access a
checkout, inject scripts, issue requests, or change repository configuration.
"""
import argparse
from hashlib import sha256
import importlib.util
import json
import os
from pathlib import Path
import select
import sys
import time

spec = importlib.util.spec_from_file_location("first_run", Path(__file__).with_name("linux_first_run.py"))
first = importlib.util.module_from_spec(spec)
spec.loader.exec_module(first)
ui = first.ui
require = first.require
Rejected = first.Rejected
FILE = "main.ets"
DEPENDENCY_FILE = "api.ets"


def descendants(root):
    pending = [root]
    for _ in range(1024):
        if not pending:
            return
        node = pending.pop()
        yield node
        count = node.get_child_count()
        require(0 <= count <= 128, "node_limit")
        children = list(ui.children(node))
        require(len(children) == count, "incomplete_tree")
        pending.extend(children)
    require(not pending, "tree_limit")


def displayed(node, frame, atspi):
    box = node.get_extents(atspi.CoordType.SCREEN)
    win = frame.get_extents(atspi.CoordType.SCREEN)
    return (min(box.width, box.height, win.width, win.height) > 0
            and box.x < win.x + win.width and box.x + box.width > win.x
            and box.y < win.y + win.height and box.y + box.height > win.y)


def root_entry(frame, atspi):
    # WebKit may map ARIA tree/treeitem to tree-table/table-cell. Bind to
    # the named file tree, not an unrelated match in a sync or revision row.
    trees = [node for node in descendants(frame) if node.get_name() == "发布文件"]
    require(len(trees) <= 1, "ambiguous_tree")
    if not trees:
        return False
    entries = []
    for node in descendants(trees[0]):
        name = (node.get_name() or "").strip()
        # WebKitGTK may flatten a single-level file tree into a list.
        if (node.get_attributes().get("computed-role") in ("treeitem", "listitem")
                or node.get_role() == getattr(atspi.Role, "TREE_ITEM", None)):
            require(name == FILE, "unexpected_directory_entry")
            require(not node.get_state_set().contains(atspi.StateType.EXPANDABLE), "not_a_regular_file")
            entries.append(node)
    require(len(entries) <= 1, "duplicate_directory_entry")
    return bool(entries and displayed(entries[0], frame, atspi))


class Directory:
    def __init__(self, manifest, alive):
        self.m = manifest
        self.alive = alive
        self.step = "overview"
        self.observed = {}
        self.stable = 0

    def advance(self, frame, atspi):
        m = self.m
        buttons, _, regions, lines = first.controls(frame, atspi)
        require(not regions and "查看原文" not in buttons and "收起原文" not in buttons, "source_controls")
        require(not any(DEPENDENCY_FILE in text or m["lib_commit"] in text or
                        text in (m["dependency"], "仓库 · " + m["dependency"])
                        or "export function " in text or "return lookup(id)" in text for text in lines),
                "foreign_directory_or_file_contents")
        require(not any(text in lines for text in ("目录不可用", "目录为空", "仓库管理授权已撤销",
                                                   "此连接未开放仓库管理")), "directory_unavailable")

        def click(name, step):
            choices = buttons.get(name, [])
            require(len(choices) <= 1, "ambiguous_control")
            if choices and choices[0].get_state_set().contains(atspi.StateType.ENABLED):
                self.alive()
                self.step = step
                ui.SearchFlow.click(atspi, choices[0])

        if self.step in ("overview", "return"):
            if not ui.overview(frame, atspi, m["workspace"], m["release"]):
                return False
            require(FILE not in lines and "发布文件" not in lines and "收起文件" not in buttons,
                    "directory_outside_repositories")
            if self.step == "return":
                return True
            click("仓库", "repositories")
            return False

        # The one-option select may expose only the option label on GTK.
        current = "当前仓库 · " + m["repository"]
        require(not any(s.startswith("当前仓库 · ") and s != current for s in lines), "wrong_repository")
        authorized = (current in lines or "仓库 · " + m["repository"] in lines
                      or (m["repository"] in lines and any(s.startswith("管理仓库") for s in lines)))
        if not authorized:
            return False
        if self.step == "repositories":
            require("发布文件" not in lines and FILE not in lines and "收起文件" not in buttons,
                    "directory_open_before_request")
            click("浏览文件", "root")
        elif self.step == "root":
            releases = {s for s in lines if s.startswith("发布 · ")}
            commits = {s for s in lines if s.startswith("提交 · ")}
            # WebKit puts the inline release in the tree's aria-describedby
            # and may expose only the commit as a separate text node.
            if not releases and any(n.get_name() == "发布文件" and
                    n.get_description() == f"发布 · {m['release']} 提交 · {m['app_commit']}"
                    for n in descendants(frame)):
                releases.add("发布 · " + m["release"])
            require(not commits or commits == {"提交 · " + m["app_commit"]}, "different_commit")
            require(not releases or releases == {"发布 · " + m["release"]}, "different_release")
            self.observed = dict(release=bool(releases), commit=bool(commits),
                                 tree="发布文件" in lines, file=FILE in lines, close="收起文件" in buttons)
            self.observed["visible_entry"] = self.observed["tree"] and root_entry(frame, atspi)
            if not all(self.observed.values()):
                self.stable = 0
                return False
            self.stable += 1
            if self.stable >= 2:
                click("收起文件", "closed")
        elif self.step == "closed":
            if ("浏览文件" in buttons and "收起文件" not in buttons and "发布文件" not in lines
                    and not any(FILE in text for text in lines)):
                click("后退", "return")
        return False


def observe(pid, manifest):
    require(sys.platform == "linux" and pid > 1 and os.geteuid() != 0
            and os.environ.get("DISPLAY", "").startswith(":")
            and os.environ.get("DBUS_SESSION_BUS_ADDRESS"), "private_session_required")
    m, _, digest = first.load_manifest(manifest)
    require(m["app_commit"] != m["lib_commit"], "identical_commits")
    import gi
    gi.require_version("Atspi", "2.0")
    from gi.repository import Atspi, GLib
    require(Atspi.init() == 0, "atspi_unavailable")
    descriptor = os.pidfd_open(pid)

    def alive():
        require(not select.select([descriptor], [], [], 0)[0], "original_host_exited")

    flow = Directory(m, alive)
    try:
        require((Path("/proc") / str(pid)).stat().st_uid == os.geteuid(), "foreign_host")
        context = GLib.MainContext.default()
        deadline = time.monotonic() + 45
        while time.monotonic() < deadline:
            time.sleep(.2)
            alive()
            for _ in range(128):
                if not context.pending():
                    break
                context.iteration(False)
            try:
                frame = first.window_for(pid, Atspi)
                if frame is not None and flow.advance(frame, Atspi):
                    alive()
                    require(sha256(manifest.read_bytes()).hexdigest() == digest, "changed_manifest")
                    return dict(observer="at-spi", pid=pid, workspace=m["workspace"], release=m["release"],
                                manifest_sha256=digest, package_sha256=m["package_sha256"],
                                directory=dict(repository=m["repository"], path="", commit=m["app_commit"],
                                               entries=[dict(name=FILE, directory=False)], closed=True,
                                               dependency_file_visible=False, dependency_repository_visible=False),
                                returned=["overview"])
            except GLib.Error:
                flow.stable = 0
        raise Rejected("deadline")
    except Exception:
        print("AT-SPI stage:", flow.step, json.dumps(flow.observed, sort_keys=True), file=sys.stderr)
        raise
    finally:
        os.close(descriptor)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("pid", type=int)
    parser.add_argument("manifest", type=Path)
    args = parser.parse_args()
    try:
        print(json.dumps(observe(args.pid, args.manifest), sort_keys=True))
    except Rejected as err:
        sys.exit("directory: " + str(err))
    except Exception as err:
        sys.exit("directory: " + type(err).__name__)
