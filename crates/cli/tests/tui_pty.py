"""Linux TUI probe. Pass --cli /abs/triai --daemon /abs/triai-daemon (with sibling reader)."""
import argparse
from contextlib import ExitStack, contextmanager
from codecs import getincrementaldecoder
import fcntl
import hashlib
import json
import os
from pathlib import Path
import pty
import re
import select
import signal
import struct
import subprocess
import tempfile
import termios
import time
import unicodedata


def require(ok, reason):
    if not ok:
        raise RuntimeError(reason)


@contextmanager
def service(daemon, env):
    with subprocess.Popen([daemon], env=env, cwd="/", stdin=subprocess.DEVNULL,
                          stdout=subprocess.PIPE, start_new_session=True) as host:
        try:
            require(select.select([host.stdout], [], [], 45)[0] and
                    os.read(host.stdout.fileno(), 6) == b"READY\n", "daemon not ready")
            yield host
        finally:
            if host.poll() is None:
                try:
                    os.killpg(host.pid, signal.SIGTERM)
                    host.wait(timeout=10)
                except subprocess.TimeoutExpired:
                    os.killpg(host.pid, signal.SIGKILL)
                    host.wait(timeout=10)


def resize(slave, rows, cols):
    fcntl.ioctl(slave, termios.TIOCSWINSZ, struct.pack("HHHH", rows, cols, 0, 0))


def exercise(cli, env, restart=None):
    master, slave = pty.openpty()
    try:
        resize(slave, 20, 80)
        saved = termios.tcgetattr(slave)
        cmd = [cli, "tui", "--workspace", "w", "--workspace", "未授权"]
        # stdout is a pipe on purpose; terminal frames must stay on stderr.
        with subprocess.Popen(cmd, env=env, cwd="/", stdin=slave, stderr=slave,
                              stdout=subprocess.PIPE, start_new_session=True) as process:
            try:
                def expect(*tokens):
                    end = time.monotonic() + 12
                    data = bytearray()
                    while True:
                        wait = end - time.monotonic()
                        require(wait > 0 and select.select([master], [], [], wait)[0],
                                "timed out waiting for " + repr(tokens))
                        data.extend(os.read(master, 65536))
                        require(len(data) <= 262144, "excess terminal output")
                        require(not re.search(rb"\x1b\[[0-9;]*m|\x1b\[\?25l", data),
                                "color or hidden cursor in monochrome mode")
                        frame = data.split(b"\x1b[2J")[-1]
                        if all(token.encode() in frame for token in tokens):
                            # A PTY read may split the next UTF-8 codepoint.
                            return getincrementaldecoder("utf-8")().decode(frame, final=False)

                if restart is not None:
                    expect("UID " + str(os.geteuid()), "已连接", "只读", "工作区  w", "发布    demo")
                    os.write(master, b"?")
                    expect("下一工作区", "重新连接当前工作区")
                    os.write(master, b"?")
                    expect("发布    demo")
                    resize(slave, 8, 19)
                    narrow = expect("只读", "发布    demo")
                    for line in narrow.splitlines():
                        require(sum(2 if unicodedata.east_asian_width(c) in ("F","W") else 1
                                    for c in line) < 19, "overflow on narrow tty")
                    resize(slave, 4, 19)
                    expect("只读", "> 1  w")
                    os.write(master, b"j")
                    expect("只读", "> 2  未授权")
                    os.write(master, b"k")
                    expect("只读", "> 1  w")
                    resize(slave, 20, 80)
                    expect("选择工作区", "未授权")
                    os.write(master, b"\x1b[B\r")
                    rejected = expect("FORBIDDEN", "工作区  未授权")
                    require("demo" not in rejected, "foreign workspace saw stale release")
                    os.write(master, b"k\r")
                    expect("已连接", "发布    demo")
                    policy = Path(env["TRIAI_STORE"]) / "policy.json"
                    hidden = policy.with_suffix(".revoked")
                    policy.rename(hidden)
                    try:
                        denied = expect("FORBIDDEN", "工作区  w")
                        require("demo" not in denied and "已连接" not in denied, "retained revoked frame")
                    finally:
                        hidden.rename(policy)
                    os.write(master, b"r")
                    expect("已连接", "发布    demo")
                    def disconnected():
                        lost = expect("DISCONNECTED", "工作区  w")
                        require("demo" not in lost and "已连接" not in lost, "retained disconnected frame")

                    restart(disconnected)
                    os.write(master, b"r")
                    expect("已连接", "发布    demo")
                    os.write(master, b"q")
                else:
                    expect("UNAVAILABLE", "工作区  w")
                    process.send_signal(signal.SIGTERM)
                expect("\x1b[?1049l")
                require(process.wait(timeout=5) == 0, "unclean terminal exit")
                require(process.stdout.read() == b"", "TUI leaked to stdout")
                require(saved == termios.tcgetattr(slave), "tty attributes not restored")
            finally:
                if process.poll() is None:
                    process.kill()
                    process.wait(timeout=5)
    finally:
        os.close(master)
        os.close(slave)


def run(args):
    cli, daemon = args.cli.resolve(strict=True), args.daemon.resolve(strict=True)
    require(daemon.with_name("triai-reader").is_file(), "missing installed reader")
    with tempfile.TemporaryDirectory(prefix="tri-tui-", dir="/tmp") as directory:
        root = Path(directory)
        env = dict(TRIAI_STORE=directory, TRIAI_WORKSPACE="w", TERM="xterm", NO_COLOR="1", LANG="C.UTF-8")
        offline = subprocess.run([cli, "tui"], env=env, cwd="/", stdin=subprocess.DEVNULL,
                                 capture_output=True, timeout=10)
        require((offline.returncode, offline.stdout, offline.stderr) == (2, b"", b"TTY_REQUIRED\n"),
                "non-tty must fail cleanly")
        exercise(cli, env)
        initial = b'{"schema":"triai/1","release":"demo","parent":null,"ids":[0,1,2,3,4],"rows":[],"dictionary":[],"objects":[],"sources":[],"approvals":[]}'
        policy = dict(workspace="w", replay=False, approved={"demo":hashlib.sha256(initial).hexdigest()})
        for name, data in [("initial.json",initial),("policy.json",json.dumps(policy).encode())]:
            with (root/name).open("xb") as out:
                os.fchmod(out.fileno(), 0o600)
                out.write(data)
        server_env = env.copy()
        if args.daemon_libs:
            libs = args.daemon_libs.resolve(strict=True)
            require(libs.is_dir() and not any(c in str(libs) for c in ":;$\n\r"), "invalid library path")
            server_env["LD_LIBRARY_PATH"] = str(libs)
        with ExitStack() as stack:
            host = stack.enter_context(service(daemon, server_env))

            def restart(check):
                nonlocal host
                require(host.poll() is None, "service unexpectedly closed")
                stack.close()
                check()
                host = stack.enter_context(service(daemon, server_env))

            exercise(cli, env, restart)
            require(host.poll() is None, "terminal closed the service")
            reply = subprocess.run([cli, "context", "--json", "{}"], cwd="/", env=env, capture_output=True,
                                   check=True, timeout=30)
            require(not reply.stderr and json.loads(reply.stdout)["release"] == "demo", "broken CLI contract")
    print(json.dumps(dict(tty="restored", authorization="read-only", revoked=True, reconnected=True,
                          daemon_restart=True, narrow_columns=19, short_rows=4, stdout="clean")))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--cli", type=Path, required=True)
    parser.add_argument("--daemon", type=Path, required=True)
    parser.add_argument("--daemon-libs", type=Path)
    run(parser.parse_args())
