"""Observe one production Tauri process inside its private Linux Xvfb/D-Bus session.

    /usr/bin/python3 -I -B linux_reconnect.py PID

The supervisor starts the w/a fixture and owns the daemon and window throughout.
stdout STOP -> stdin STOPPED (the original daemon and its connections are gone)
stdout START -> stdin STARTED (the same published store is readable again)
stdout JSON on success. Lines are newline terminated and flushed. No daemon
control, JavaScript injection, global keyboard input or process teardown here.
AT-SPI can observe text in the accessibility tree, not synthesized speech.
"""
import argparse
import importlib.util
import json
import os
from pathlib import Path
import select
import sys
import time

spec = importlib.util.spec_from_file_location("connected", Path(__file__).with_name("linux_connected.py"))
ui = importlib.util.module_from_spec(spec)
spec.loader.exec_module(ui)

UNAVAILABLE = "本机服务不可用。"
RESTORED = ("重试成功，已核对当前发布。", "连接已恢复，已核对当前发布。")
SETTINGS = "工作区 w · 发布 a · 规则 " + ui.RULES
OVERVIEW = {"当前可查发布 · a", "工作区 w · 规则 " + ui.RULES}


def handshake(pidfd, command):
    expected = {"STOP": b"STOPPED\n", "START": b"STARTED\n"}[command]
    print(command, flush=True)
    deadline = time.monotonic() + 45
    for byte in expected:
        ready, _, _ = select.select([pidfd, sys.stdin], [], [], max(0, deadline - time.monotonic()))
        if pidfd in ready or sys.stdin not in ready:
            raise RuntimeError("target exited or supervisor timeout")
        if os.read(sys.stdin.fileno(), 1) != bytes([byte]):
            raise RuntimeError("invalid supervisor acknowledgement")


def read_tree(window, atspi):
    pending = [(window, False)]
    buttons, lines = {}, set()
    document = alert = False
    for _ in range(768):
        if not pending:
            break
        node, parent_alert = pending.pop()
        name = (node.get_name() or "").strip()
        role = node.get_role()
        document |= role == atspi.Role.DOCUMENT_WEB or (
            role == atspi.Role.DOCUMENT_TEXT and name == ui.TITLE)
        # WebKitGTK may expose a generic numeric role for an ARIA live region.
        # Check the computed role and actual politeness on the same ancestor.
        attributes = node.get_attributes()
        in_alert = parent_alert or role == atspi.Role.ALERT or (
            attributes.get("computed-role") == "alert"
            and attributes.get("live") == "assertive"
        )
        if role == atspi.Role.PUSH_BUTTON:
            buttons.setdefault(name, []).append(node)
        text = node.get_text_iface()
        content = (atspi.Text.get_text(text, 0, -1) or "") if text else ""
        for raw in (name, content):
            if any(message in raw for message in ui.ERRORS if message != "本机服务不可用"):
                raise RuntimeError("unexpected service error or changed authorization")
            for value in raw.splitlines():
                line = value.strip().replace("\u00a0", " ")
                if not line:
                    continue
                if line.startswith("当前可查发布 · ") and line not in OVERVIEW:
                    raise RuntimeError("overview changed release")
                if (line.startswith("工作区 ") and " · 规则 " in line
                        and line not in OVERVIEW and line != SETTINGS):
                    raise RuntimeError("unexpected workspace, release or rule version")
                lines.add(line)
                if UNAVAILABLE in line and in_alert:
                    alert = True
        pending.extend((child, in_alert) for child in ui.children(node))
    if pending:
        raise RuntimeError("unexpectedly large accessible tree")
    return document, lines, buttons, alert


def button(buttons, label, atspi):
    choices = buttons.get(label, [])
    if len(choices) > 1:
        raise RuntimeError("ambiguous accessible control")
    if choices and choices[0].get_state_set().contains(atspi.StateType.ENABLED):
        return choices[0]
    return None


def run(pid):
    if (sys.platform != "linux" or pid <= 1 or os.geteuid() == 0 or
            not all(os.environ.get(k) for k in ("DISPLAY", "DBUS_SESSION_BUS_ADDRESS"))):
        raise RuntimeError("expected a private unprivileged desktop session and target PID")
    import gi
    gi.require_version("Atspi", "2.0")
    from gi.repository import Atspi, GLib

    if Atspi.init() != 0:
        raise RuntimeError("AT-SPI unavailable")
    pidfd = os.pidfd_open(pid)
    context = GLib.MainContext.default()
    result = dict(observer="at-spi", pid=pid, workspace="w", release="a", rule_version=ui.RULES)
    stage = "initial-overview"
    deadline = time.monotonic() + 40
    alert_seen = False
    recovered_since = None

    def alive():
        if select.select([pidfd], [], [], 0)[0]:
            raise RuntimeError("original target exited")

    def activate(node):
        alive()
        try:
            ui.SearchFlow.click(Atspi, node)
        except GLib.Error:
            raise RuntimeError("ambiguous accessible action receipt") from None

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
                if not frames:
                    time.sleep(0.2)
                    continue
                document, lines, buttons, alert = read_tree(frames[0], Atspi)
                if not document:
                    time.sleep(0.2)
                    continue
                offline = any(UNAVAILABLE in line for line in lines)
                overview = OVERVIEW <= lines and "搜索代码" in buttons
                if stage == "initial-overview" and overview and not offline:
                    alive()
                    stage = "stopping"
                    handshake(pidfd, "STOP")
                    stage = "open-settings"
                    deadline = time.monotonic() + 40
                elif stage == "open-settings" and overview:
                    if offline:
                        raise RuntimeError("service failed before the requested navigation")
                    settings = button(buttons, "设置", Atspi)
                    if settings is not None:
                        activate(settings)
                        stage = "unavailable"
                elif stage == "unavailable":
                    alert_seen |= alert
                    if SETTINGS in lines:
                        raise RuntimeError("service still responded after shutdown")
                    retry = button(buttons, "重试", Atspi)
                    if offline and not overview and retry is not None:
                        result.update(unavailable=True, retry_button=True, alert_role=alert_seen)
                        alive()
                        stage = "restarting"
                        handshake(pidfd, "START")
                        stage = "retry"
                        deadline = time.monotonic() + 40
                elif stage == "retry" and offline:
                    retry = button(buttons, "重试", Atspi)
                    if retry is not None:
                        activate(retry)
                        stage = "settings-confirmed"
                elif stage == "settings-confirmed" and not offline and SETTINGS in lines:
                    recovered_since = recovered_since or time.monotonic()
                    announcement = any(message in line for message in RESTORED for line in lines)
                    back = button(buttons, "后退", Atspi)
                    if back is not None and (announcement or time.monotonic() - recovered_since >= 2):
                        result.update(retried=True, same_release=True, recovery_text=announcement)
                        activate(back)
                        stage = "return-overview"
                elif stage == "return-overview" and overview and not offline and SETTINGS not in lines:
                    alive()
                    result.update(returned_to_overview=True)
                    print(json.dumps(result, sort_keys=True), flush=True)
                    return
            except GLib.Error:
                # Accessible objects can disappear during a navigation. Only
                # tree reads may be repeated; actions and handshakes may not.
                pass
            time.sleep(0.2)
        raise RuntimeError("reconnect observation timed out")
    except Exception:
        print("AT-SPI stage:", stage, file=sys.stderr, flush=True)
        raise
    finally:
        os.close(pidfd)


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("pid", type=int)
    run(parser.parse_args().pid)
