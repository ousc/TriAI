"""Probe the packaged Linux host without a service or injected WebView scripts.

In a disposable, already network-isolated Linux session, as a normal user:
  /usr/bin/python3 -I -B apps/desktop/e2e/native/linux_window.py \
      apps/desktop/src-tauri/target/release/triai-desktop

Use a trusted release built with custom-protocol (not offline-smoke).
Needs dbus-x11, xvfb, xauth, python3-gi, gir1.2-atspi-2.0 and at-spi2-core.
No desktop, bus, home directory, credential or service environment is inherited.
A workspace name without a store must not enable first-run selection.
This checks the rendered unavailable state, not a successful service connection,
offline resource integrity, clean shutdown, or a complete desktop workflow.
"""
from hashlib import sha256
import json
import os
from pathlib import Path
import signal
import socket
import subprocess
import sys
import tempfile
import time


def inspect_window(app, atspi):
    def children(node):
        for i in range(min(node.get_child_count(), 128)):
            child = node.get_child_at_index(i)
            if child is not None:
                yield child

    for application in children(atspi.get_desktop(0)):
        if application.get_process_id() != app.pid:
            continue
        for window in children(application):
            if window.get_role() != atspi.Role.FRAME:
                continue
            if not window.get_state_set().contains(atspi.StateType.SHOWING):
                continue
            pending = [window]
            document = retry = unavailable = False
            for _ in range(256):
                if not pending:
                    break
                node = pending.pop()
                role = node.get_role()
                name = node.get_name() or ""
                # WebKitGTK can expose the HTML root as a titled text document.
                document |= role == atspi.Role.DOCUMENT_WEB or (
                    role == atspi.Role.DOCUMENT_TEXT and name == "TriAI · 代码知识库"
                )
                retry |= role == atspi.Role.PUSH_BUTTON and name == "重试"
                text = node.get_text_iface()
                if "本机服务不可用。" in name or (
                    text and "本机服务不可用。" in (atspi.Text.get_text(text, 0, -1) or "")
                ):
                    unavailable = True
                pending.extend(children(node))
            if document and retry and unavailable:
                return True
    return False


def inspect_session(binary):
    import gi
    gi.require_version("Atspi", "2.0")
    from gi.repository import Atspi, GLib
    if Atspi.init() != 0:
        raise RuntimeError("AT-SPI unavailable")
    with subprocess.Popen([binary], stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL,
                          stderr=subprocess.DEVNULL) as app:
        try:
            deadline = time.monotonic() + 30
            context = GLib.MainContext.default()
            while time.monotonic() < deadline:
                if app.poll() is not None:
                    raise RuntimeError("host exited before the window was verified")
                while context.pending():
                    context.iteration(False)
                try:
                    if inspect_window(app, Atspi) and app.poll() is None:
                        return
                except GLib.Error:
                    # WebKit may replace an accessible object during loading.
                    pass
                time.sleep(0.2)
            raise RuntimeError("host document, unavailable notice or retry button missing")
        finally:
            if app.poll() is None:
                app.terminate()
                try:
                    app.wait(timeout=5)
                except subprocess.TimeoutExpired:
                    app.kill()
                    app.wait()


def probe(binary):
    if sys.platform != "linux" or os.geteuid() == 0:
        raise RuntimeError("run unprivileged on Linux")
    if not binary.is_file() or binary.is_symlink() or not os.access(binary, os.X_OK):
        raise ValueError("expected a trusted executable file")
    if {name for _, name in socket.if_nameindex()} != {"lo"}:
        raise RuntimeError("requires an isolated network namespace with only loopback")
    with socket.socket() as sock:
        sock.settimeout(1)
        if sock.connect_ex(("127.0.0.1", 5173)) == 0:
            raise RuntimeError("development server is running")
    binary = binary.resolve()
    digest = sha256(binary.read_bytes()).hexdigest()
    with tempfile.TemporaryDirectory() as home:
        runtime = Path(home) / "runtime"
        runtime.mkdir(mode=0o700)
        env = dict(HOME=home, TRIAI_WORKSPACE="offline", XDG_RUNTIME_DIR=str(runtime), PATH="/usr/bin:/bin",
                   LANG="C.UTF-8", GDK_BACKEND="x11", LIBGL_ALWAYS_SOFTWARE="1")
        # A new X display and bus keep discovery away from unrelated windows.
        command = ["/usr/bin/xvfb-run", "-a", "/usr/bin/dbus-run-session", "--",
                   "/usr/bin/python3", "-I", "-B", "-c",
                   "import runpy,sys; runpy.run_path(sys.argv[1])['inspect_session'](sys.argv[2])",
                   str(Path(__file__).resolve()), str(binary)]
        with subprocess.Popen(command, cwd=home, env=env, stdin=subprocess.DEVNULL,
                              stdout=subprocess.DEVNULL, start_new_session=True) as worker:
            try:
                if worker.wait(timeout=50):
                    raise RuntimeError("window probe failed")
            finally:
                if worker.poll() is None:
                    os.killpg(worker.pid, signal.SIGKILL)
                    worker.wait()
    if sha256(binary.read_bytes()).hexdigest() != digest:
        raise RuntimeError("host binary changed during observation")
    print(json.dumps(dict(binary_sha256=digest, window="visible", document="web",
                          service="unavailable", retry_button=True, observer="at-spi")))


if __name__ == "__main__":
    if len(sys.argv) != 2:
        sys.exit("usage: linux_window.py TRUSTED_RELEASE_BINARY")
    probe(Path(sys.argv[1]))
