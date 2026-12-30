"""Observe a disconnected production desktop PID on an isolated Linux Xvfb.

The supervisor owns the display, bus, app and empty profile. No WebView
injection, service connection, input synthesis or change to motion settings.
"""
import ctypes as c
import json
import os
import select
import socket
import sys
import time


ART = "TriAI · 金月下，三位宁芙围拢在一滴蜜旁"
PLAY, PAUSE = "播放品牌动画", "暂停品牌动画"
DURATION = 4.2


def require(condition, message):
    if not condition:
        raise RuntimeError(message)


def focus(pid):
    # Xvfb runs without a window manager. Find the single top-level window
    # advertising both the supervised PID and the production title.
    x = c.CDLL("libX11.so.6")
    ptr, word, integer = c.c_void_p, c.c_ulong, c.c_int
    x.XOpenDisplay.restype = ptr
    x.XDefaultRootWindow.restype = x.XInternAtom.restype = word
    display = ptr(x.XOpenDisplay(None))
    require(display, "X display unavailable")

    def prop(window, key, width):
        atom = word(x.XInternAtom(display, key, 1))
        if not atom.value:
            return None
        kind, fmt, count, rest, data = word(), integer(), word(), word(), ptr()
        try:
            status = x.XGetWindowProperty(display, window, atom, c.c_long(0), c.c_long(128),
                                          0, word(0), c.byref(kind), c.byref(fmt),
                                          c.byref(count), c.byref(rest), c.byref(data))
            if status or not data or fmt.value != width or rest.value:
                return None
            if width == 32:
                # Format 32 properties are returned in native longs by Xlib.
                return c.cast(data, c.POINTER(word))[0] if count.value == 1 else None
            return c.string_at(data, count.value)
        finally:
            if data:
                x.XFree(data)

    children = c.POINTER(word)()
    try:
        root, parent, count = word(), word(), c.c_uint()
        require(x.XQueryTree(display, word(x.XDefaultRootWindow(display)), c.byref(root),
                             c.byref(parent), c.byref(children), c.byref(count)),
                "cannot inspect private X display")
        candidates = []
        for index in range(count.value):
            window = word(children[index])
            if (prop(window, b"_NET_WM_PID", 32) == pid
                    and (prop(window, b"_NET_WM_NAME", 8) or b"").startswith(b"TriAI")):
                candidates.append(window)
        require(len(candidates) == 1, "missing or ambiguous production X window")
        window = candidates[0]
        x.XSetInputFocus(display, window, 2, word(0))
        x.XSync(display, 0)
        current, revert = word(), integer()
        x.XGetInputFocus(display, c.byref(current), c.byref(revert))
        require(current.value == window.value, "could not focus the production window")
    finally:
        if children:
            x.XFree(children)
        x.XCloseDisplay(display)


def children(node):
    for index in range(min(node.get_child_count(), 128)):
        child = node.get_child_at_index(index)
        if child is not None:
            yield child


def snapshot(pid, api):
    frames = []
    for app in children(api.get_desktop(0)):
        for frame in children(app):
            if frame.get_role() == api.Role.FRAME and frame.get_state_set().contains(api.StateType.SHOWING):
                require(app.get_process_id() == pid and not frames, "unexpected visible window")
                frames.append(frame)
    pending = frames[:]
    document = unavailable = retry = art = False
    control = None
    for _ in range(512):
        if not pending:
            break
        node = pending.pop()
        role, name = node.get_role(), (node.get_name() or "").strip()
        document |= role == api.Role.DOCUMENT_WEB or (
            role == api.Role.DOCUMENT_TEXT and name == "TriAI · 代码知识库")
        if not unavailable:
            text = node.get_text_iface()
            unavailable = "本机服务不可用。" in name or bool(
                text and "本机服务不可用。" in (api.Text.get_text(text, 0, -1) or ""))
        if role == api.Role.PUSH_BUTTON:
            retry |= name == "重试" and node.get_action_iface() is not None
            if name in (PLAY, PAUSE):
                require(control is None, "ambiguous animation toggle")
                control = (name, node)
        if name == ART:
            art |= role == api.Role.IMAGE or node.get_attributes().get("computed-role") == "img"
        pending.extend(children(node))
    require(not pending, "oversized accessibility tree")
    return control, dict(document=document, unavailable=unavailable, retry=retry, illustration=art)


def observe(pid):
    require(sys.platform == "linux" and pid > 1 and os.geteuid() != 0
            and {name for _, name in socket.if_nameindex()} == {"lo"}
            and os.environ.get("DISPLAY", "").startswith(":")
            and os.environ.get("DBUS_SESSION_BUS_ADDRESS"), "expected an isolated non-root Linux session")
    import gi
    gi.require_version("Atspi", "2.0")
    from gi.repository import Atspi, GLib
    require(Atspi.init() == 0, "AT-SPI unavailable")
    context = GLib.MainContext.default()
    descriptor = os.pidfd_open(pid)

    def alive():
        require(not select.select([descriptor], [], [], 0)[0], "original desktop exited")

    def wait(expected, timeout, hold=0):
        start = time.monotonic()
        state = {}
        while time.monotonic() - start < timeout:
            alive()
            while context.pending():
                context.iteration(False)
            try:
                toggle, state = snapshot(pid, Atspi)
            except GLib.Error:
                time.sleep(0.05)
                continue
            state["toggle"] = toggle[0] if toggle else None
            if toggle and all(state.values()):
                if expected is None or expected == toggle[0]:
                    if time.monotonic() - start >= hold:
                        return toggle
                elif hold:
                    raise RuntimeError("paused scene resumed without user input")
            time.sleep(0.08)
        raise RuntimeError(f"expected {expected or 'launch screen'}; observed {state}")

    def activate(button):
        alive()
        action = button.get_action_iface()
        started = time.monotonic()
        require(action is not None and Atspi.Action.do_action(action, 0), "toggle activation failed")
        return started

    try:
        first, _ = wait(None, 30)
        focus(pid)
        # The intro may have started before attachment. Time only complete
        # cycles explicitly started by this observer.
        _, play = wait(PLAY, 8)
        start = activate(play)
        wait(PAUSE, 2)
        time.sleep(1.45)
        _, pause = wait(PAUSE, 1)
        paused = activate(pause)
        wait(PLAY, 2)
        _, resume = wait(PLAY, 7, hold=DURATION + 0.3)
        resumed = activate(resume)
        wait(PAUSE, 2)
        _, replay = wait(PLAY, 6)
        remaining = time.monotonic() - resumed
        active = paused - start + remaining
        require(0.5 < remaining < 3.95 and DURATION - 0.5 <= active <= DURATION + 1.2,
                f"resume did not preserve animation progress ({remaining:.2f}s remaining, {active:.2f}s active)")
        start = activate(replay)
        wait(PAUSE, 2)
        wait(PLAY, 7)
        elapsed = time.monotonic() - start
        require(DURATION - 0.35 <= elapsed <= DURATION + 1.2, f"unexpected replay duration {elapsed:.2f}s")
        alive()
        return dict(window="focused", service="unavailable", retry_button=True, illustration=ART,
                    initial_toggle=first, paused=True, resumed=True, auto_stopped=True,
                    active_seconds=round(active, 3), replay_seconds=round(elapsed, 3))
    finally:
        os.close(descriptor)


if __name__ == "__main__":
    if len(sys.argv) != 2:
        sys.exit("usage: linux_brand.py DESKTOP_PID")
    print(json.dumps(observe(int(sys.argv[1])), ensure_ascii=False))
