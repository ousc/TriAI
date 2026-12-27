"""Verify the seed_calls fixture via the production WebView, without injecting JS.

In an existing private Xvfb / D-Bus session on the overview page:
  /usr/bin/python3 -I -B linux_calls.py PID [--honey-id ID] [--source f --offset 0 [--missing]]
Or start a trusted release in a fresh session on an isolated Linux runner:
  TRIAI_STORE=/absolute/store TRIAI_WORKSPACE=w /usr/bin/python3 -I -B \
      linux_calls.py /absolute/triai-desktop a [--honey-id ID]

The service must already serve tools/ci/service_pair.py's seed_calls release.
The default expects a summary without source access. Only an already authorized
PID can request the one-byte call-site span. No replay or package is accepted.
With --missing, the fixture controller removes the test object after READY and
replies REMOVED, then restores it after MISSING and replies RESTORED. Each
signal is one newline-terminated line. Only the controller touches the store.
"""
import argparse
from hashlib import sha256
import importlib.util
import json
import os
from pathlib import Path
import select
import signal
import socket
import subprocess
import sys
import tempfile
import time

spec = importlib.util.spec_from_file_location("connected", Path(__file__).with_name("linux_connected.py"))
ui = importlib.util.module_from_spec(spec)
spec.loader.exec_module(ui)

WORKSPACE, RELEASE = "w", "a"
CALLER, TARGET, SITE, CALLEE = 256, 257, 258, 259
ARGS = [TARGET, SITE, CALLEE]
# reader/wire.rs hashes the compact JSON tuple with numeric Nat literals.
IDENTITY = json.dumps([WORKSPACE, RELEASE, "R18", ARGS], separators=(",", ":"))
HONEY = sha256(IDENTITY.encode()).hexdigest()
EDGE = f"{CALLER} → {CALLEE} {SITE}"
RULE = f"R18({TARGET}, {SITE}, {CALLEE})"
RESULT = f"{ui.QUERY} · symbol · {CALLER} · 精确"
MISSING_NOTICE = "调用原文读取失败 · 归档异常"
DENIED = ("蜜读取失败", "当前连接无法解析这份蜜", "关系不成立", "构建目标不可用",
          "原文授权已撤销")


def region_text(node, atspi, depth=0):
    # WebKit may expose text on the region or on its paragraph children.
    # Compare the entire value, including whitespace, never a substring.
    if depth > 6 or node.get_child_count() > 16:
        raise RuntimeError("unexpected source region structure")
    text = node.get_text_iface()
    value = (atspi.Text.get_text(text, 0, -1) or "") if text else ""
    nested = "".join(region_text(child, atspi, depth + 1) for child in ui.children(node))
    if value and not value.strip("\ufffc"):
        return nested
    if value and nested and value != nested:
        raise RuntimeError("ambiguous source region")
    return value or nested


class Calls(ui.SearchFlow):
    def __init__(self, alive, source=None, offset=None, missing=False):
        super().__init__()
        self.alive = alive
        self.observed = {}
        self.seen_id = None
        self.source = source
        self.offset = offset
        self.span = None
        self.missing = missing
        self.signal = b""
        self.retried = False

    def received(self, expected):
        # Keep servicing AT-SPI while the controller changes the fixture.
        if not select.select([sys.stdin], [], [], 0)[0]:
            return False
        part = os.read(sys.stdin.fileno(), len(expected) + 1 - len(self.signal))
        if not part or not expected.startswith(self.signal + part):
            raise RuntimeError("unexpected fixture controller response")
        self.signal += part
        if self.signal != expected:
            return False
        self.signal = b""
        return True

    def missing_object(self, atspi, buttons, lines, regions):
        metadata = {line for line in lines if line.startswith(("仓库 · ", "字节偏移 · "))}
        if regions or self.source in lines or any("字节偏移" in line for line in lines):
            raise RuntimeError("missing object exposed a source fragment or offset")
        if (metadata != self.summary_metadata or not any(MISSING_NOTICE in line for line in lines)
                or len(buttons.get("重试", [])) != 1):
            return
        if self.step == "missing":
            self.step = "restore"
            print("MISSING", flush=True)
            return
        if not self.received(b"RESTORED\n"):
            return
        self.move(atspi, buttons, "重试", "source")
        self.retried = True

    def move(self, atspi, buttons, name, step):
        controls = buttons.get(name, [])
        if not controls:
            return
        if len(controls) != 1:
            raise RuntimeError("ambiguous control in the calls fixture")
        self.alive()
        self.step = step
        self.click(atspi, controls[0])
        print("AT-SPI stage:", step, file=sys.stderr, flush=True)

    def advance(self, window, atspi):
        if self.step in ("overview", "input", "submit", "return"):
            return super().advance(window, atspi, WORKSPACE, RELEASE)
        pending, buttons, lines, regions = [window], {}, set(), []
        for _ in range(768):
            if not pending:
                break
            node = pending.pop()
            name = (node.get_name() or "").strip()
            if node.get_role() == atspi.Role.PUSH_BUTTON:
                buttons.setdefault(name, []).append(node)
            if name == "调用原文":
                regions.append(node)
            text = node.get_text_iface()
            content = (atspi.Text.get_text(text, 0, -1) or "") if text else ""
            for value in (name, content):
                # ui.ERRORS also contains the generic substring 读取失败.
                checked = value
                if self.missing and self.step in ("missing", "restore", "source"):
                    checked = value.replace(MISSING_NOTICE, "")
                if any(error in checked for error in ui.ERRORS + DENIED):
                    raise RuntimeError("host rejected a request or displayed a contradictory result")
                for line in value.replace("\ufffc", "\n").splitlines():
                    # WebKit derives list item names from the repository and offset paragraphs.
                    # Validate those paragraphs individually, never their concatenated parent.
                    if node.get_role() == atspi.Role.LIST_ITEM and line.strip().startswith("仓库 · "):
                        continue
                    lines.add(line.strip().replace("\u00a0", " "))
            pending.extend(ui.children(node))
        if pending:
            raise RuntimeError("unexpectedly large fixture page")
        if len(regions) > 1 or any(name.startswith(("导出", "离线回放")) for name in buttons):
            raise RuntimeError("ambiguous source region or unexpected export control")
        if "f f" in lines or ("f" in lines and self.step not in ("source", "closed")):
            raise RuntimeError("fixture bytes visible outside the authorized source view")
        if self.step in ("missing", "restore") and (regions or any("字节偏移" in v for v in lines)):
            raise RuntimeError("source metadata appeared before explicit retry")
        if self.source is None and (regions or {"查看原文", "收起原文"} & buttons.keys()):
            raise RuntimeError("unexpected source access on a summary-only connection")
        ids = [label.removeprefix("查看蜜 ") for label in buttons if label.startswith("查看蜜 ")]
        if ids and ids != [HONEY]:
            raise RuntimeError("call edge has an unexpected honey identity")
        result = RESULT in lines and f"精确候选 · {ui.QUERY}" in lines
        edge = EDGE in lines and f"实体 {CALLER} · 发布 {RELEASE}" in lines
        self.observed = dict(result=result, edge=edge, honey_button=bool(ids),
                             honey_heading=f"发布 {RELEASE} · 蜜 {HONEY}" in lines,
                             relation=RULE in lines, member="关系成立" in lines,
                             scope=f"适用范围 · 发布 {RELEASE}" in lines)
        if self.step == "results" and result:
            self.move(atspi, buttons, "查看调用", "calls")
        elif self.step in ("calls", "back_to_calls") and edge and ids and "切换为上游调用" in buttons:
            if self.step == "calls":
                self.seen_id = ids[0]
                self.move(atspi, buttons, "查看蜜 " + self.seen_id, "summary")
            elif ids[0] == self.seen_id:
                self.move(atspi, buttons, "后退", "back_to_search")
        elif self.step in ("summary", "remove", "missing", "restore", "source", "closed"):
            if not all(self.observed[key] for key in ("honey_heading", "relation", "member", "scope")):
                return False
            if self.source is None:
                if any("仅限关系摘要" in line for line in lines):
                    self.move(atspi, buttons, "后退", "back_to_calls")
                return False
            if self.step in ("summary", "remove"):
                if regions or "收起原文" in buttons:
                    raise RuntimeError("source displayed before explicit request")
                # Repository context belongs to the summary even with the excerpt closed.
                self.summary_metadata = {line for line in lines if line.startswith(("仓库 · ", "字节偏移 · "))}
                if self.summary_metadata != {"仓库 · r"}:
                    return False
                if self.missing:
                    if len(buttons.get("查看原文", [])) != 1:
                        return False
                    if self.step == "summary":
                        self.step = "remove"
                        print("READY", flush=True)
                        return False
                    if not self.received(b"REMOVED\n"):
                        return False
                self.move(atspi, buttons, "查看原文", "missing" if self.missing else "source")
            elif self.step in ("missing", "restore"):
                self.missing_object(atspi, buttons, lines, regions)
            elif self.step == "source":
                if self.missing and (not self.retried or "重试" in buttons
                                     or any(MISSING_NOTICE in line for line in lines)):
                    return False
                repositories = {line for line in lines if line.startswith("仓库 · ")}
                offsets = {line for line in lines if line.startswith("字节偏移 · ")}
                self.observed.update(region=bool(regions), repository=repositories == {"仓库 · r"},
                                     offset=offsets == {f"字节偏移 · {self.offset}"})
                if not regions or not self.observed["repository"] or not self.observed["offset"]:
                    return False
                box = regions[0].get_extents(atspi.CoordType.SCREEN)
                frame = window.get_extents(atspi.CoordType.SCREEN)
                if (min(box.width, box.height) < 1 or box.x >= frame.x + frame.width or
                        box.y >= frame.y + frame.height or box.x + box.width <= frame.x or
                        box.y + box.height <= frame.y):
                    return False
                observed = region_text(regions[0], atspi).encode("utf-8")
                if not observed:
                    return False
                if observed != self.source.encode("utf-8"):
                    raise RuntimeError("visible span differs from the authorized call-site bytes")
                self.span = dict(repository="r", offset=self.offset, length=len(observed),
                                 sha256=sha256(observed).hexdigest())
                if self.retried:
                    self.span["recovered"] = True
                self.move(atspi, buttons, "收起原文", "closed")
            elif (self.span and not regions and "收起原文" not in buttons and "查看原文" in buttons
                  and self.source not in lines and self.summary_metadata == {
                      line for line in lines if line.startswith(("仓库 · ", "字节偏移 · "))}):
                self.span["closed"] = True
                self.move(atspi, buttons, "后退", "back_to_calls")
        elif self.step == "back_to_search" and result and "查看调用" in buttons:
            self.move(atspi, buttons, "后退", "return")
        return False


def observe(pid, source=None, offset=None, missing=False):
    if (source, offset) not in ((None, None), ("f", 0)) or (missing and source is None):
        raise ValueError("expected the exact one-byte seed_calls call-site span")
    if pid <= 1 or os.geteuid() == 0 or not all(os.environ.get(k) for k in ("DISPLAY", "DBUS_SESSION_BUS_ADDRESS")):
        raise RuntimeError("expected a private unprivileged desktop session and host PID")
    import gi
    gi.require_version("Atspi", "2.0")
    from gi.repository import Atspi, GLib
    if Atspi.init() != 0:
        raise RuntimeError("AT-SPI unavailable")
    descriptor = os.pidfd_open(pid)
    target = select.poll()
    target.register(descriptor, select.POLLIN)

    def alive():
        if target.poll(0):
            raise RuntimeError("target host exited")

    flow = Calls(alive, source, offset, missing)
    context = GLib.MainContext.default()
    deadline = time.monotonic() + (75 if missing else 45)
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
                    receipt = dict(observer="at-spi", pid=pid, workspace=WORKSPACE, release=RELEASE,
                                   query=ui.QUERY, caller=str(CALLER), callee=str(CALLEE), site=str(SITE),
                                   summary=dict(honey_id=flow.seen_id, relation="R18",
                                                args=list(map(str, ARGS)), member=True),
                                   returned=["calls", "search", "overview"])
                    if source is not None:
                        if not flow.span or not flow.span.get("closed"):
                            raise RuntimeError("missing verified source open/close")
                        receipt["source"] = flow.span
                    return receipt
            except GLib.Error:
                pass  # WebKit can replace accessible objects during navigation.
            time.sleep(0.2)
        raise RuntimeError("calls probe timed out")
    except Exception:
        print("AT-SPI failed:", flow.step, json.dumps(flow.observed), file=sys.stderr)
        raise
    finally:
        os.close(descriptor)


def launch(binary):
    with subprocess.Popen([binary], stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL,
                          stderr=subprocess.DEVNULL) as app:
        try:
            return observe(app.pid)
        finally:
            if app.poll() is None:
                app.terminate()
                try:
                    app.wait(timeout=5)
                except subprocess.TimeoutExpired:
                    app.kill()
                    app.wait()


def probe(binary, release):
    if os.geteuid() == 0 or {name for _, name in socket.if_nameindex()} != {"lo"}:
        raise RuntimeError("requires an unprivileged runner with only loopback")
    if not binary.is_file() or binary.is_symlink() or not os.access(binary, os.X_OK):
        raise ValueError("expected trusted release executable")
    store = Path(os.environ["TRIAI_STORE"])
    if not store.is_absolute() or not (store / ".triai-ipc/local.sock").is_socket():
        raise ValueError("missing service endpoint")
    if os.environ["TRIAI_WORKSPACE"] != WORKSPACE or release != RELEASE:
        raise ValueError("expected the w/a fixture")
    binary = binary.resolve()
    digest = sha256(binary.read_bytes()).hexdigest()
    with tempfile.TemporaryDirectory() as home:
        runtime = Path(home) / "runtime"
        runtime.mkdir(mode=0o700)
        env = dict(HOME=home, XDG_RUNTIME_DIR=str(runtime), PATH="/usr/bin:/bin",
                   LANG="C.UTF-8", GDK_BACKEND="x11", LIBGL_ALWAYS_SOFTWARE="1",
                   TRIAI_STORE=str(store), TRIAI_WORKSPACE=WORKSPACE)
        command = ["/usr/bin/xvfb-run", "-a", "/usr/bin/dbus-run-session", "--",
                   "/usr/bin/python3", "-I", "-B", "-c",
                   "import runpy,sys,json; print(json.dumps(runpy.run_path(sys.argv[1])['launch'](sys.argv[2])))",
                   str(Path(__file__).resolve()), str(binary)]
        with subprocess.Popen(command, cwd=home, env=env, stdin=subprocess.DEVNULL,
                              stdout=subprocess.PIPE, start_new_session=True) as worker:
            try:
                output, _ = worker.communicate(timeout=65)
                if worker.returncode:
                    raise RuntimeError("calls window probe failed")
            finally:
                if worker.poll() is None:
                    os.killpg(worker.pid, signal.SIGKILL)
                    worker.wait()
    if sha256(binary.read_bytes()).hexdigest() != digest:
        raise RuntimeError("host binary changed during observation")
    return dict(json.loads(output), binary_sha256=digest)


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("target", help="existing host PID or trusted host binary")
    parser.add_argument("release", nargs="?")
    parser.add_argument("--honey-id", help="independently observed service handle")
    parser.add_argument("--source", help="expected seed_calls call-site fragment, authorized PID only")
    parser.add_argument("--offset", type=int, help="expected byte offset")
    parser.add_argument("--missing", action="store_true", help="require an observed failure, restore and UI retry")
    args = parser.parse_args()
    if args.honey_id is not None and args.honey_id != HONEY:
        parser.error("independent handle does not match seed_calls")
    if args.missing or args.source is not None or args.offset is not None:
        if args.release is not None or args.source != "f" or args.offset != 0:
            parser.error("only the authorized PID fixture accepts --source f --offset 0")
    result = (observe(int(args.target), args.source, args.offset, args.missing) if args.release is None
              else probe(Path(args.target), args.release))
    print(json.dumps(result))
