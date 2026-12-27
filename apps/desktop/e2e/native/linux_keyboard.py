"""Observe real keyboard navigation on a private Xvfb / AT-SPI desktop.

Run as linux_session.py's --probe in an isolated, unprivileged Linux session.
The supervisor owns the application, the w/a store and the display. Its calls
mode additionally passes the seed's expected honey ID. No daemon interaction
or WebView injection takes place here.
"""
import argparse
import ctypes as c
from hashlib import sha256
import importlib.util
import json
import os
from pathlib import Path
import select
import socket
import sys
import time

spec = importlib.util.spec_from_file_location("connected", Path(__file__).with_name("linux_connected.py"))
ui = importlib.util.module_from_spec(spec)
spec.loader.exec_module(ui)

CTRL, K, ESC, DOWN, HOME, ENTER = 0xffe3, ord("k"), 0xff1b, 0xff54, 0xff50, 0xff0d
ENTRY = "查找命令与符号"
CLOSE = "关闭命令面板"
ORIGIN = "搜索代码"


class Keyboard:
    def __init__(self):
        self.x = c.CDLL("libX11.so.6")
        self.xt = c.CDLL("libXtst.so.6")
        self.x.XOpenDisplay.restype = c.c_void_p
        self.x.XKeysymToKeycode.argtypes = (c.c_void_p, c.c_ulong)
        self.x.XKeysymToKeycode.restype = c.c_ubyte
        self.xt.XTestFakeKeyEvent.argtypes = (c.c_void_p, c.c_uint, c.c_int, c.c_ulong)
        self.display = c.c_void_p(self.x.XOpenDisplay(None))
        if not self.display:
            raise RuntimeError("private X display unavailable")

    def chord(self, *symbols):
        codes = [self.x.XKeysymToKeycode(self.display, symbol) for symbol in symbols]
        if not all(codes):
            raise RuntimeError("missing X key mapping")
        pressed = []
        try:
            for code in codes:
                if not self.xt.XTestFakeKeyEvent(self.display, code, 1, 0):
                    raise RuntimeError("XTest press failed")
                pressed.append(code)
        finally:
            released = [self.xt.XTestFakeKeyEvent(self.display, code, 0, 0) for code in reversed(pressed)]
            self.x.XSync(self.display, 0)
            if not all(released):
                raise RuntimeError("XTest release failed")

    def close(self):
        self.x.XCloseDisplay(self.display)


def snapshot(pid, atspi):
    frames = []
    for app in ui.children(atspi.get_desktop(0)):
        for frame in ui.children(app):
            if frame.get_role() != atspi.Role.FRAME or not frame.get_state_set().contains(atspi.StateType.SHOWING):
                continue
            if app.get_process_id() != pid or frames:
                raise RuntimeError("expected only the supervised frame on the private display")
            frames.append(frame)
    if not frames:
        return None
    window = frames[0]
    overview = ui.overview(window, atspi, "w", "a")
    pending = [window]
    buttons, labels, focused = {}, set(), set()
    for _ in range(768):
        if not pending:
            break
        node = pending.pop()
        name = (node.get_name() or "").strip()
        labels.add(name)
        if node.get_state_set().contains(atspi.StateType.FOCUSED):
            focused.add(name)
        role = node.get_role()
        # WebKitGTK can project a button with aria-haspopup="dialog" as
        # COMBO_BOX. Only the named trigger receives this alternate role.
        # The dialog itself uses the same name and must never count here.
        trigger = name == "命令面板" and (
            role in (atspi.Role.COMBO_BOX, getattr(atspi.Role, "PUSH_BUTTON_MENU", None))
            or node.get_attributes().get("computed-role") == "button"
        )
        if role == atspi.Role.PUSH_BUTTON or trigger:
            if name in buttons and name in (CLOSE, ORIGIN, "命令面板", "精确搜索"):
                raise RuntimeError("ambiguous keyboard control")
            buttons[name] = node
        pending.extend(ui.children(node))
    if pending:
        raise RuntimeError("oversized accessibility tree")
    return overview, buttons, labels, focused


def observe(pid):
    if (sys.platform != "linux" or pid <= 1 or os.geteuid() == 0
            or {name for _, name in socket.if_nameindex()} != {"lo"}
            or not os.environ.get("DISPLAY", "").startswith(":")
            or not os.environ.get("DBUS_SESSION_BUS_ADDRESS")
            or os.environ.get("TRIAI_WORKSPACE") != "w"):
        raise RuntimeError("expected isolated Linux session with w/a")
    import gi
    gi.require_version("Atspi", "2.0")
    from gi.repository import Atspi, GLib
    if Atspi.init() != 0:
        raise RuntimeError("AT-SPI unavailable")
    context = GLib.MainContext.default()
    descriptor = os.pidfd_open(pid)
    keys = None
    stage = "overview"
    observed = {}
    deadline = time.monotonic() + 50

    def alive():
        if select.select([descriptor], [], [], 0)[0]:
            raise RuntimeError("original window exited")

    try:
        keys = Keyboard()
        while time.monotonic() < deadline:
            time.sleep(0.15)
            alive()
            while context.pending():
                context.iteration(False)
            try:
                tree = snapshot(pid, Atspi)
            except GLib.Error:
                continue  # WebKit may replace accessible objects during a read.
            if tree is None:
                continue
            overview, buttons, labels, focused = tree
            opened = ENTRY in labels and CLOSE in buttons
            closed = ENTRY not in labels and CLOSE not in buttons
            # WebKit may expose focus on the active option of an ARIA combobox.
            ready = opened and any(name == ENTRY or name.startswith("概览") for name in focused)
            observed = dict(overview=overview, entry=ENTRY in labels, close=CLOSE in buttons,
                            input_focus=ENTRY in focused, original_focus=ORIGIN in focused,
                            search="精确搜索" in buttons, trigger="命令面板" in buttons,
                            trigger_label="命令面板" in labels, search_focus="搜索" in focused,
                            overview_focus=any(name.startswith("概览") for name in focused))
            alive()
            if stage == "overview" and overview and closed and "命令面板" in buttons:
                # Establish a distinct origin. Subsequent interactions are XTest only.
                Atspi.Component.grab_focus(buttons[ORIGIN])
                stage = "origin"
            elif stage == "origin" and overview and ORIGIN in focused:
                keys.chord(CTRL, K)
                stage = "opened"
            elif stage == "opened" and ready:
                keys.chord(ESC)
                stage = "restore"
            elif stage == "restore" and closed and overview and ORIGIN in focused:
                keys.chord(CTRL, K)
                stage = "reopened"
            elif stage == "reopened" and ready:
                # The published navigation order starts with overview, repositories,
                # knowledge, search. Selection must actually open the fourth route.
                for symbol in (HOME, DOWN, DOWN, DOWN):
                    alive()
                    keys.chord(symbol)
                    time.sleep(0.08)
                stage = "selection"
            elif stage == "selection" and opened:
                keys.chord(ENTER)
                stage = "search"
            elif (stage == "search" and closed and not overview and "精确搜索" in buttons
                  and "搜索" in focused and "命令面板" in buttons):
                keys.chord(CTRL, K)
                stage = "return"
            elif stage == "return" and ready:
                keys.chord(HOME)
                stage = "home"
            elif stage == "home" and opened:
                keys.chord(ENTER)
                stage = "returned"
            elif stage == "returned" and overview and closed and "概览" in focused:
                alive()
                return dict(observer="at-spi+xtest", pid=pid, workspace="w", release="a",
                            rule_version=ui.RULES, shortcut="Ctrl+K", escape=True,
                            restored_focus=ORIGIN, routes=["overview", "search", "overview"],
                            destination_focus=True)
        raise RuntimeError("keyboard observation timed out")
    except Exception:
        print("AT-SPI keyboard:", stage, json.dumps(observed), file=sys.stderr, flush=True)
        raise
    finally:
        if keys is not None:
            keys.close()
        os.close(descriptor)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("pid", type=int)
    parser.add_argument("--honey-id")
    args = parser.parse_args()
    if args.honey_id is not None and args.honey_id != sha256(b'["w","a","R18",[257,258,259]]').hexdigest():
        parser.error("unexpected calls fixture")
    print(json.dumps(observe(args.pid), sort_keys=True), flush=True)
