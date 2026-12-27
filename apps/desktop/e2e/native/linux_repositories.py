"""Exercise the repository controls on an existing, authorized test window.

Within its private Xvfb and D-Bus session:
    /usr/bin/python3 -I -B linux_repositories.py PID [--branches]

Use a disposable w/a fixture with one authorized repository r, tracking main
and periodic synchronization initially enabled. The probe uses the visible
controls only. It never starts, stops or injects a bridge into the target.
--branches additionally requires preauthorized dev with standard/base and
only main tracked initially. It restores main before untracking dev.
"""
import argparse
import importlib.util
import json
import os
from pathlib import Path
import re
import select
import sys
import time

spec = importlib.util.spec_from_file_location("connected", Path(__file__).with_name("linux_connected.py"))
ui = importlib.util.module_from_spec(spec)
spec.loader.exec_module(ui)

POLICY = re.compile(r"定时同步 · (已启用|已暂停|已关闭) · ([1-9][0-9]*) 秒")
DENIED = ("仓库管理授权已撤销", "此连接未开放仓库管理", "跟踪配置已变化",
          "未能核对同步状态", "仓库授权失效")
DRAFT = {"跟踪标识": "dev", "分支短名": "dev", "构建配置标识": "standard", "依赖快照标识": "base"}


class Flow:
    def __init__(self, alive, branches=False):
        self.alive = alive
        self.branches = branches
        self.focused = None
        self.typed = set()
        self.step = "overview"
        self.interval = None
        self.diagnostics = {}

    def click(self, atspi, buttons, label, next_step):
        nodes = buttons.get(label, [])
        if len(nodes) > 1:
            raise RuntimeError("ambiguous control")
        if not nodes or not nodes[0].get_state_set().contains(atspi.StateType.ENABLED):
            return
        self.alive()
        # Never retry a mutation after an ambiguous action receipt.
        self.step = next_step
        ui.SearchFlow.click(atspi, nodes[0])
        print("AT-SPI:", label, "->", next_step, file=sys.stderr, flush=True)

    def edit(self, atspi, buttons, fields):
        self.diagnostics.update(fields=sorted(fields), entered=sorted(self.typed))
        if "确认添加跟踪" not in buttons or fields.keys() != DRAFT.keys():
            return
        for label, expected in DRAFT.items():
            node, current = fields[label]
            if label in self.typed:
                if current != expected:
                    return
                continue
            if current:
                raise RuntimeError("refusing to overwrite an existing tracking draft")
            self.alive()
            if self.focused != label:
                # Focus before the XTest click so WebKit scrolls the editor
                # into view. Re-read its screen coordinates on the next poll.
                atspi.Component.grab_focus(node)
                self.focused = label
                return
            frame = node.get_extents(atspi.CoordType.SCREEN)
            if not node.get_state_set().contains(atspi.StateType.FOCUSED) or frame.y < 0:
                return
            self.typed.add(label)
            ui.SearchFlow.type_query(atspi, node, expected)
            return
        self.click(atspi, buttons, "确认添加跟踪", "added")

    def branch_step(self, atspi, buttons, fields, lines):
        tracking = {name.removeprefix("取消跟踪 ") for name in buttons if name.startswith("取消跟踪 ")}
        main = "跟踪分支 · main · main"
        dev = "跟踪分支 · dev · dev"
        default = " · 默认"
        main_default = main + default in lines
        dev_default = dev + default in lines
        self.diagnostics.update(main_default=main_default, dev_default=dev_default,
                                dev_tracked="dev" in tracking, branch_count=len(tracking))
        if self.step == "resumed":
            if "dev" in tracking:
                raise RuntimeError("refusing to change an existing dev tracking")
            if tracking == {"main"} and main_default:
                self.click(atspi, buttons, "添加跟踪", "edit")
        elif self.step == "edit":
            self.edit(atspi, buttons, fields)
        elif self.step in ("removed", "readback"):
            if (tracking == {"main"} and main_default and not dev_default and dev not in lines
                    and "确认取消跟踪" not in buttons and "添加跟踪" in buttons):
                self.click(atspi, buttons, "后退", "reopen" if self.step == "removed" else "return")
        elif tracking == {"main", "dev"}:
            if self.step == "added" and main_default and dev in lines:
                # Adding a branch schedules a scan. Its completion advances
                # the expected revision, so read the new state before editing.
                self.click(atspi, buttons, "刷新同步状态", "refreshed")
            elif self.step == "refreshed" and main_default and dev in lines:
                if "同步空闲" not in " ".join(lines):
                    self.click(atspi, buttons, "刷新同步状态", "refreshed")
                    return
                self.click(atspi, buttons, "设为默认 dev", "dev_default")
            elif self.step == "dev_default" and dev_default and main in lines:
                self.click(atspi, buttons, "设为默认 main", "main_default")
            elif self.step == "main_default" and main_default and dev in lines:
                self.click(atspi, buttons, "取消跟踪 dev", "confirm")
            elif self.step == "confirm" and main_default and "停止跟踪 dev，保留历史快照。" in lines:
                self.click(atspi, buttons, "确认取消跟踪", "removed")

    def advance(self, window, atspi):
        if self.step in ("overview", "reopen", "return"):
            if not ui.overview(window, atspi, "w", "a"):
                return False
            if self.step == "return":
                return True
        pending = [window]
        buttons, lines, policies, fields = {}, set(), set(), {}
        for _ in range(768):
            if not pending:
                break
            node = pending.pop()
            name = (node.get_name() or "").strip()
            role = node.get_role()
            if role == atspi.Role.PUSH_BUTTON:
                buttons.setdefault(name, []).append(node)
            text = node.get_text_iface()
            content = (atspi.Text.get_text(text, 0, -1) or "") if text else ""
            if self.step == "edit" and text and role in (atspi.Role.ENTRY, atspi.Role.TEXT, atspi.Role.EMBEDDED):
                for label in DRAFT:
                    if name == label or name.startswith(label + " "):
                        if label in fields:
                            raise RuntimeError("ambiguous tracking field")
                        fields[label] = (node, content)
            for raw in (name, content):
                if any(message in raw for message in ui.ERRORS + DENIED):
                    raise RuntimeError("service or repository management unavailable")
                for line in raw.splitlines():
                    line = line.strip().replace("\u00a0", " ")
                    lines.add(line)
                    match = POLICY.fullmatch(line)
                    if match:
                        policies.add((match[1], int(match[2])))
            pending.extend(ui.children(node))
        if pending:
            raise RuntimeError("unexpectedly large accessible tree")
        if self.step in ("overview", "reopen"):
            self.click(atspi, buttons, "仓库", "initial" if self.step == "overview" else "readback")
            return False
        # Older WebKitGTK builds expose the single option as a menu item and
        # concatenate the tracking name, default marker and branch in one cell.
        repository = "当前仓库 · r" in lines or (
            "r" in lines and any(s.startswith("管理仓库") for s in lines))
        branch = any(s.startswith("跟踪分支 · main · ") for s in lines) or (
            "跟踪目标" in lines and any(s.startswith("重绑 ") for s in buttons)
            and any(s == "main" or s.endswith(" · 默认main") for s in lines))
        self.diagnostics = dict(panel="分支与同步" in lines, repository=repository, branch=branch,
                                policy=sorted(policies), pause="暂停定时同步" in buttons,
                                resume="恢复定时同步" in buttons)
        if any(s.startswith("当前仓库 · ") and s != "当前仓库 · r" for s in lines):
            raise RuntimeError("unexpected repository")
        if ("分支与同步" not in lines or not repository or not branch or len(policies) != 1
                or "刷新同步状态" not in buttons or "正在核对同步状态…" in lines):
            return False
        state, seconds = next(iter(policies))
        if seconds != 60:
            raise RuntimeError("sync interval changed unexpectedly")
        if self.step == "initial":
            if state != "已启用":
                raise RuntimeError("fixture must start with periodic sync enabled and unpaused")
            self.interval = seconds
            self.click(atspi, buttons, "暂停定时同步", "paused")
        elif self.step == "paused" and state == "已暂停":
            self.click(atspi, buttons, "恢复定时同步", "resumed")
        elif self.branches and state == "已启用" and "暂停定时同步" in buttons:
            self.branch_step(atspi, buttons, fields, lines)
        elif self.step == "resumed" and state == "已启用" and "暂停定时同步" in buttons:
            self.click(atspi, buttons, "后退", "reopen")
        elif self.step == "readback" and state == "已启用" and "暂停定时同步" in buttons:
            self.click(atspi, buttons, "后退", "return")
        return False


def run(pid, branches=False):
    if pid <= 1 or os.geteuid() == 0 or not all(os.environ.get(k) for k in ("DISPLAY", "DBUS_SESSION_BUS_ADDRESS")):
        raise RuntimeError("expected a private unprivileged desktop session and target PID")
    import gi
    gi.require_version("Atspi", "2.0")
    from gi.repository import Atspi, GLib

    if Atspi.init() != 0:
        raise RuntimeError("AT-SPI unavailable")
    fd = os.pidfd_open(pid)
    target = select.poll()
    target.register(fd, select.POLLIN)

    def alive():
        if target.poll(0):
            raise RuntimeError("target host exited")

    flow = Flow(alive, branches)
    context = GLib.MainContext.default()
    deadline = time.monotonic() + (80 if branches else 45)
    try:
        while time.monotonic() < deadline:
            alive()
            while context.pending():
                context.iteration(False)
            try:
                frames = [frame for app in ui.children(Atspi.get_desktop(0))
                          if app.get_process_id() == pid for frame in ui.children(app)
                          if frame.get_role() == Atspi.Role.FRAME
                          and frame.get_state_set().contains(Atspi.StateType.SHOWING)]
                if len(frames) > 1:
                    raise RuntimeError("ambiguous target frames")
                if frames and flow.advance(frames[0], Atspi):
                    alive()
                    receipt = dict(observer="at-spi", pid=pid, workspace="w", release="a",
                                   repository="r", branch="main", interval_seconds=flow.interval,
                                   pause_observed=True, resume_observed=True,
                                   reopened=True, returned_to_overview=True)
                    if branches:
                        receipt["branches"] = dict(added="dev", profile="standard", dependencies="base",
                                                   defaults=["main", "dev", "main"], untracked="dev")
                    print(json.dumps(receipt))
                    return
            except GLib.Error:
                # A navigation may invalidate accessible objects mid-traversal.
                pass
            time.sleep(0.2)
        raise RuntimeError("timed out waiting for repository state")
    except Exception:
        print("AT-SPI stage:", flow.step, json.dumps(flow.diagnostics, ensure_ascii=False),
              file=sys.stderr, flush=True)
        raise
    finally:
        os.close(fd)


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("pid", type=int)
    parser.add_argument("--branches", action="store_true")
    args = parser.parse_args()
    run(args.pid, args.branches)
