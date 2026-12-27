"""Linux PTY probe for a terminal-specific repository management grant."""
import argparse
from contextlib import contextmanager
import fcntl
import hashlib
import json
import os
from pathlib import Path
import pty
import select
import signal
import struct
import subprocess
import sys
import tempfile
import termios
import time

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
from service_pair import require, seed

ENTER = b"\x1b[?1049h"
CLEAR = b"\x1b[H\x1b[2J"
LEAVE = b"\x1b[?1049l"
FOOTER = "Enter 连接".encode()
ADMIN = "已连接 · 管理"
READ = "已连接 · 只读"


class Screen:
    """Only accept visible text from one complete repaint, never joined redraws."""
    def __init__(self, master):
        self.master = master
        self.data = bytearray()
        self.cursor = 0
        self.entered = False
        self.read_only = False

    def receive(self, deadline):
        timeout = deadline - time.monotonic()
        require(timeout > 0 and select.select([self.master], [], [], timeout)[0],
                "timeout waiting for terminal")
        chunk = os.read(self.master, 65536)
        require(chunk and len(self.data) + len(chunk) <= 1024 * 1024, "unbounded or closed terminal")
        self.data.extend(chunk)

    def frame(self, deadline):
        while True:
            end = self.data.find(FOOTER, self.cursor)
            if end >= 0:
                end += len(FOOTER)
                packet = bytes(self.data[self.cursor:end])
                prefix = CLEAR if self.entered else ENTER + CLEAR
                require(packet.startswith(prefix), "unexpected terminal preamble")
                text = packet[len(prefix):].decode("utf-8")
                require(all(c.isprintable() or c in "\r\n" for c in text),
                        "non-text terminal command or color sequence")
                lines = text.splitlines()
                require(not self.read_only or ADMIN not in lines, "management grant revived")
                self.entered = True
                self.cursor = end
                return lines
            self.receive(deadline)

    def expect(self, *lines):
        deadline = time.monotonic() + 15
        while True:
            frame = self.frame(deadline)
            if all(line in frame for line in lines):
                return frame

    def key(self, key):
        require(os.write(self.master, key) == len(key), "short terminal input")

    def restored(self):
        deadline = time.monotonic() + 8
        while LEAVE not in self.data[self.cursor:]:
            self.receive(deadline)
        while self.data.find(FOOTER, self.cursor) >= 0:
            self.frame(deadline)
        require(self.entered and self.data[self.cursor:] == LEAVE, "unclean terminal exit")


@contextmanager
def pty_pair():
    master, slave = pty.openpty()
    try:
        fcntl.ioctl(slave, termios.TIOCSWINSZ, struct.pack("HHHH", 24, 100, 0, 0))
        yield master, slave
    finally:
        os.close(master)
        os.close(slave)


@contextmanager
def terminal():
    with pty_pair() as (master, slave):
        saved = termios.tcgetattr(slave)
        screen = Screen(master)
        yield screen, slave
        screen.restored()
        require(termios.tcgetattr(slave) == saved, "tty attributes were not restored")


@contextmanager
def child(command, env, slave):
    with subprocess.Popen(command, env=env, cwd="/", stdin=slave, stderr=slave,
                          stdout=subprocess.PIPE, start_new_session=True) as process:
        try:
            yield process
        finally:
            if process.poll() is None:
                try:
                    os.killpg(process.pid, signal.SIGTERM)
                    process.wait(timeout=8)
                except subprocess.TimeoutExpired:
                    os.killpg(process.pid, signal.SIGKILL)
                    process.wait(timeout=8)


def ready(host):
    deadline = time.monotonic() + 45
    message = bytearray()
    while len(message) < 6:
        timeout = deadline - time.monotonic()
        require(timeout > 0 and select.select([host.stdout], [], [], timeout)[0],
                "management host startup timeout")
        piece = os.read(host.stdout.fileno(), 6-len(message))
        require(piece, "management host exited before ready")
        message.extend(piece)
    require(message == b"READY\n", "unexpected host startup message")


def clean_exit(process):
    require(process.wait(timeout=20) == 0, "unclean process exit")
    require(select.select([process.stdout], [], [], 5)[0] and
            os.read(process.stdout.fileno(), 1) == b"", "unexpected CLI or host output")


def connected(screen, status):
    frame = screen.expect("triAI  ·  UID " + str(os.geteuid()), status, "工作区  w", "发布    a")
    require([line for line in frame if line.startswith("已连接")] == [status],
            "ambiguous permission display")


def retry(screen, status):
    screen.key(b"r")
    transition = screen.expect("正在连接", "工作区  w")
    require(not any(line.startswith(("已连接", "发布    ")) for line in transition),
            "old session data during reconnect")
    connected(screen, status)


def context(cli, env):
    reply = subprocess.run([cli, "context", "--json", "{}"], env=env, cwd="/",
                           stdin=subprocess.DEVNULL, capture_output=True, timeout=20, check=True)
    data = json.loads(reply.stdout)
    require(not reply.stderr and data["workspace"] == "w" and data["release"] == "a" and
            data["rule_version"] == "triai/1", "unexpected CLI context")
    return data


def verify_child(host, cli, slave):
    # The observer must be seeing the approved executable on this exact PTY.
    tasks = Path("/proc") / str(host.pid) / "task"
    candidates = set()
    for path in tasks.glob("*/children"):
        try:
            for pid in path.read_text().split():
                proc = Path("/proc") / pid
                if ((proc/"exe").samefile(cli) and
                        all(os.path.samestat((proc/"fd"/fd).stat(), os.fstat(slave))
                            for fd in ("0", "2"))):
                    candidates.add(pid)
        except FileNotFoundError:
            continue  # Transient reader worker exited.
    require(host.poll() is None and len(candidates) == 1, "missing pinned terminal child")
    return candidates.pop()


def approve(root, fields, mode=0o600):
    path = root/"tui.json"
    with path.open("xb") as out:
        os.fchmod(out.fileno(), mode)
        out.write(json.dumps(fields).encode())
    return path


def reject(command, env, root, grant):
    for change, mode in (({"cli_sha256":"0"*64}, 0o600), ({"workspace":"other"}, 0o600),
                         ({"uid":os.geteuid() ^ 1}, 0o600), ({}, 0o644)):
        path = approve(root, {**grant, **change}, mode)
        try:
            with pty_pair() as (master, slave):
                saved = termios.tcgetattr(slave)
                with child(command, env, slave) as host:
                    require(host.wait(timeout=30) > 0 and select.select([host.stdout], [], [], 5)[0]
                            and not os.read(host.stdout.fileno(), 1),
                            "invalid grant accepted")
                require(saved == termios.tcgetattr(slave), "rejected session changed tty")
                if select.select([master], [], [], 0)[0]:
                    data = os.read(master, 65536)
                    require(b"\x1b" not in data and ADMIN.encode() not in data,
                            "invalid grant started a terminal")
        finally:
            path.unlink()


def exercise(command, host_env, cli, env, grant_path):
    with terminal() as (admin, slave), child(command, host_env, slave) as host:
        ready(host)
        connected(admin, ADMIN)
        pid = verify_child(host, cli, slave)
        initial = context(cli, env)
        # Same binary, uid, store, workspace and terminal options; no private
        # descriptor for an independently launched client.
        with terminal() as (other, tty), child([cli, "tui", "--workspace", "w"], env, tty) as ordinary:
            other.read_only = True
            connected(other, READ)
            retry(admin, ADMIN)
            hidden = grant_path.with_suffix(".disabled")
            grant_path.rename(hidden)
            try:
                connected(admin, READ)
                admin.read_only = True
                retry(other, READ)
                require(context(cli, env) == initial, "management revocation affected ordinary reads")
            finally:
                hidden.rename(grant_path)
            retry(admin, READ)
            require(verify_child(host, cli, slave) == pid, "terminal replaced on revocation")
            other.key(b"q")
            clean_exit(ordinary)
        admin.key(b"q")
        clean_exit(host)
    # Restoring the approval only authorizes a fresh host-bound child.
    with terminal() as (fresh, slave), child(command, host_env, slave) as host:
        ready(host)
        connected(fresh, ADMIN)
        pid = verify_child(host, cli, slave)
        os.kill(int(pid), signal.SIGTERM)
        clean_exit(host)


def run(args):
    require(sys.platform == "linux", "Linux PTYs required")
    cli, daemon = args.cli.resolve(strict=True), args.daemon.resolve(strict=True)
    require(cli != daemon and daemon.with_name("triai-reader").is_file(), "invalid binary pair")
    command = [daemon, "--tui", cli]
    with tempfile.TemporaryDirectory(prefix="tri-tui-", dir="/tmp") as directory:
        root = Path(directory)
        seed(root)
        env = dict(TRIAI_STORE=directory, TRIAI_WORKSPACE="w", TERM="xterm",
                   NO_COLOR="1", LANG="C.UTF-8")
        host_env = env.copy()
        if args.daemon_libs:
            libs = args.daemon_libs.resolve(strict=True)
            require(libs.is_dir() and not any(c in str(libs) for c in ":;$\n\r"), "invalid daemon libs")
            host_env["LD_LIBRARY_PATH"] = str(libs)
        grant = dict(workspace="w", uid=os.geteuid(), cli_sha256=hashlib.sha256(cli.read_bytes()).hexdigest())
        reject(command, host_env, root, grant)
        exercise(command, host_env, cli, env, approve(root, grant))
    print(json.dumps(dict(terminal="management", isolated_reader=True, revoked_to="read-only",
                          reconnected="read-only", fresh_host="management", tty="restored",
                          stdout="clean", invalid_grants_rejected=4)))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--cli", type=Path, required=True)
    parser.add_argument("--daemon", type=Path, required=True)
    parser.add_argument("--daemon-libs", type=Path)
    run(parser.parse_args())
