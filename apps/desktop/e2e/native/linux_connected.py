"""Observe a production Tauri window against an already running local test daemon.

TRIAI_STORE=/absolute/test/store TRIAI_WORKSPACE=w /usr/bin/python3 -I -B \
    apps/desktop/e2e/native/linux_connected.py /absolute/triai-desktop RELEASE [--search]

Use the same disposable Linux environment, AT-SPI dependencies and trusted
custom-protocol binary as linux_window.py. Supply the expected release from an
independent publication receipt. This does not start or stop the service,
pass management handles, or certify the full desktop workflow.
--search checks the exact serialized identity of symbol 256 in service_pair.seed
and returns to the same published overview using the host's Back button.
"""
import argparse
from hashlib import sha256
import importlib.util
import json
import os
from pathlib import Path
import signal
import socket
import subprocess
import sys
import tempfile

TITLE = "triAI · 代码知识库"
RULES = "triai/1"
QUERY = '["a"]'
ERRORS = ("本机服务不可用", "连接中断", "工作区授权已撤销", "当前授权无法访问",
          "尚未发布首个版本", "指定发布不可用", "请求超时", "服务响应与当前请求不匹配",
          "本机服务繁忙", "无法加载本地页面", "读取失败", "链接无效")


def children(node):
    for i in range(min(node.get_child_count(), 128)):
        child = node.get_child_at_index(i)
        if child is not None:
            yield child


def overview(window, atspi, workspace, release):
    expected = {f"当前可查发布 · {release}", f"工作区 {workspace} · 规则 {RULES}"}
    found = set()
    document = search = False
    pending = [window]
    for _ in range(512):
        if not pending:
            break
        node = pending.pop()
        role = node.get_role()
        name = (node.get_name() or "").strip()
        document |= role == atspi.Role.DOCUMENT_WEB or (
            role == atspi.Role.DOCUMENT_TEXT and name == TITLE
        )
        search |= role == atspi.Role.PUSH_BUTTON and name == "搜索代码"
        text = node.get_text_iface()
        content = (atspi.Text.get_text(text, 0, -1) or "") if text else ""
        for value in (name, content):
            if any(message in value for message in ERRORS):
                raise RuntimeError("host reported an unavailable or rejected session")
            for line in value.splitlines():
                line = line.strip().replace("\u00a0", " ")
                if line in expected:
                    found.add(line)
                elif line.startswith("当前可查发布 · ") or (
                        line.startswith("工作区 ") and " · 规则 " in line):
                    raise RuntimeError("window displays a different release or workspace")
        pending.extend(children(node))
    return not pending and document and search and found == expected


class SearchFlow:
    """One transition per poll. Do not retain remote controls across renders."""

    def __init__(self):
        self.step = "overview"

    @staticmethod
    def type_query(atspi, entry, value=QUERY):
        # WebKitGTK can expose input[type=search] as Text without EditableText.
        # Send real keystrokes on this probe's private xvfb-run display.
        import ctypes as c
        box = entry.get_extents(atspi.CoordType.SCREEN)
        if box.x < 0 or box.y < 0 or min(box.width, box.height) < 1:
            raise RuntimeError("input field not visible")
        x = c.CDLL("libX11.so.6")
        xt = c.CDLL("libXtst.so.6")
        x.XOpenDisplay.restype = c.c_void_p
        display = c.c_void_p(x.XOpenDisplay(None))
        if not display:
            raise RuntimeError("private X display unavailable")
        try:
            xt.XTestFakeMotionEvent(display, -1, box.x + box.width // 2, box.y + box.height // 2, c.c_ulong(0))
            for down in (1, 0):
                xt.XTestFakeButtonEvent(display, 1, down, c.c_ulong(0))
            x.XSync(display, 0)
            import time
            time.sleep(0.2)
            def key(symbol, down):
                code = x.XKeysymToKeycode(display, symbol)
                if not code or not xt.XTestFakeKeyEvent(display, code, down, c.c_ulong(0)):
                    raise RuntimeError("cannot type on private X display")
            for char in value:
                if char == '"':
                    key(0xffe1, 1)  # Shift_L on the default Xvfb US keymap
                key(ord(char), 1)
                key(ord(char), 0)
                if char == '"':
                    key(0xffe1, 0)
            x.XSync(display, 0)
        finally:
            x.XCloseDisplay(display)

    @staticmethod
    def click(atspi, node):
        action = node.get_action_iface()
        if action is None or not atspi.Action.do_action(action, 0):
            raise RuntimeError("AT-SPI could not activate the button")

    def advance(self, window, atspi, workspace, release):
        if self.step == "return":
            return overview(window, atspi, workspace, release)
        if self.step == "overview" and not overview(window, atspi, workspace, release):
            return False
        buttons, fields, lines = {}, [], set()
        pending = [window]
        for _ in range(512):
            if not pending:
                break
            node = pending.pop()
            name = (node.get_name() or "").strip()
            role = node.get_role()
            text = node.get_text_iface()
            value = (atspi.Text.get_text(text, 0, -1) or "") if text else ""
            for raw in (name, value):
                if any(message in raw for message in ERRORS):
                    raise RuntimeError("host rejected the search session")
                lines.update(line.strip().replace("\u00a0", " ") for line in raw.splitlines())
            if role == atspi.Role.PUSH_BUTTON:
                buttons[name] = node
            elif text and (name == "检索内容" or name.startswith("检索内容 ")):
                fields.append((node, value))
            pending.extend(children(node))
        if pending:
            raise RuntimeError("unexpectedly large search page")
        if self.step == "overview" and "搜索代码" in buttons:
            self.click(atspi, buttons["搜索代码"])
            self.step = "input"
        elif self.step == "input" and len(fields) == 1 and "精确搜索" in buttons:
            entry = fields[0][0]
            self.type_query(atspi, entry)
            self.step = "submit"
        elif self.step == "submit" and len(fields) == 1 and fields[0][1] == QUERY:
            submit = buttons.get("精确搜索")
            if submit and submit.get_state_set().contains(atspi.StateType.ENABLED):
                self.click(atspi, submit)
                self.step = "results"
        elif self.step == "results" and f"精确候选 · {QUERY}" in lines:
            if (f"{QUERY} · symbol · 256 · 精确" in lines
                    and {"查看调用", "查找引用", "后退"} <= buttons.keys()):
                self.click(atspi, buttons["后退"])
                self.step = "return"
        return False


def observe(binary, release, mode="overview"):
    # Reuse the original process lifetime, GI initialization, polling and
    # cleanup. Only this observer subprocess receives the connected predicate.
    spec = importlib.util.spec_from_file_location("window_probe", Path(__file__).with_name("linux_window.py"))
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    workspace = os.environ["TRIAI_WORKSPACE"]
    flow = SearchFlow() if mode == "--search" else None
    inspect = flow.advance if flow else overview

    def connected(app, atspi):
        for application in children(atspi.get_desktop(0)):
            if application.get_process_id() != app.pid:
                continue
            for window in children(application):
                if (window.get_role() == atspi.Role.FRAME
                        and window.get_state_set().contains(atspi.StateType.SHOWING)
                        and inspect(window, atspi, workspace, release)):
                    return True
        return False

    module.inspect_window = connected
    try:
        module.inspect_session(binary)
    except RuntimeError as error:
        if str(error) == "host document, unavailable notice or retry button missing":
            if flow:
                raise RuntimeError(f"search window verification stalled at {flow.step}") from None
            raise RuntimeError("connected overview with expected workspace and release missing") from None
        raise


def probe(binary, release, search=False):
    if sys.platform != "linux" or os.geteuid() == 0:
        raise RuntimeError("run unprivileged on Linux")
    if {name for _, name in socket.if_nameindex()} != {"lo"}:
        raise RuntimeError("requires an isolated network namespace with only loopback")
    with socket.socket() as sock:
        sock.settimeout(1)
        if sock.connect_ex(("127.0.0.1", 5173)) == 0:
            raise RuntimeError("development server is running")
    if not binary.is_file() or binary.is_symlink() or not os.access(binary, os.X_OK):
        raise ValueError("expected a trusted executable file")
    store = Path(os.environ["TRIAI_STORE"])
    workspace = os.environ["TRIAI_WORKSPACE"]
    if not store.is_absolute() or not store.is_dir() or not (store / ".triai-ipc/local.sock").is_socket():
        raise ValueError("expected a local test store with an existing daemon endpoint")
    if any(not value.strip() or not value.isprintable() for value in (workspace, release)):
        raise ValueError("expected workspace and release identities")
    binary = binary.resolve()
    digest = sha256(binary.read_bytes()).hexdigest()
    with tempfile.TemporaryDirectory() as home:
        runtime = Path(home) / "runtime"
        runtime.mkdir(mode=0o700)
        env = dict(HOME=home, XDG_RUNTIME_DIR=str(runtime), PATH="/usr/bin:/bin",
                   LANG="C.UTF-8", GDK_BACKEND="x11", LIBGL_ALWAYS_SOFTWARE="1",
                   TRIAI_STORE=str(store), TRIAI_WORKSPACE=workspace)
        command = ["/usr/bin/xvfb-run", "-a", "/usr/bin/dbus-run-session", "--",
                   "/usr/bin/python3", "-I", "-B", "-c",
                   "import runpy,sys; runpy.run_path(sys.argv[1])['observe'](*sys.argv[2:])",
                   str(Path(__file__).resolve()), str(binary), release]
        if search:
            command.append("--search")
        with subprocess.Popen(command, cwd=home, env=env, stdin=subprocess.DEVNULL,
                              stdout=subprocess.DEVNULL, start_new_session=True) as worker:
            try:
                if worker.wait(timeout=50):
                    raise RuntimeError("connected window probe failed")
            finally:
                if worker.poll() is None:
                    os.killpg(worker.pid, signal.SIGKILL)
                    worker.wait()
    if sha256(binary.read_bytes()).hexdigest() != digest:
        raise RuntimeError("host binary changed during observation")
    receipt = dict(binary_sha256=digest, window="visible", page="overview",
                   workspace=workspace, release=release, rule_version=RULES,
                   service="connected", observer="at-spi")
    if search:
        receipt["search"] = dict(query=QUERY, kind="symbol", entity="256", source="exact",
                                 returned_to_overview=True)
    print(json.dumps(receipt))


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("binary", type=Path)
    parser.add_argument("release")
    parser.add_argument("--search", action="store_true", help="check the service_pair.seed search result and return")
    args = parser.parse_args()
    probe(args.binary, args.release, args.search)
