"""Exercise the installed_window example in a disposable, loopback-only Linux session.

Run under xvfb-run -a dbus-run-session -- as an unprivileged user. The example
expects a private test store and an explicitly pinned desktop binary. Only the
test host may use an alternate native library directory.
--branches uses the repository controls probe. --source instead requires
linux_calls.py and checks the authorized source window with replay disabled.
--source --missing withholds only the call-site object between the visible
summary and the failed source read, then restores it before the UI retries.
"""
import argparse
import base64
from contextlib import contextmanager
import hashlib
import json
import os
from pathlib import Path
import re
import select
import signal
import subprocess
import sys
import tempfile
import time

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
from linux_search import daemon_env, isolation, trusted
from service_pair import require, seed, seed_calls, verify_calls


def source_bytes(root):
    raw = (root/"initial.json").read_bytes()
    policy = json.loads((root/"policy.json").read_bytes())
    require(policy == dict(workspace="w", replay=False, approved={"a":hashlib.sha256(raw).hexdigest()})
            and policy["replay"] is False, "source fixture requires replay disabled")
    package = json.loads(raw)
    require(package["release"] == "a" and package["schema"] == "triai/1"
            and ["rangeAt",[258,261,0,1]] in package["rows"]
            and ["fileIn",[263,261,262,264]] in package["rows"]
            and [s for s in package["sources"] if s[1] == 264] ==
                [[["calleeName",[258,258]],264,0,1,"fixture/1"]]
            and len(package["objects"]) == 2 and set(dict(package["objects"])) == {"manifest",264},
            "wrong source identity")
    blob = base64.b64decode(dict(package["objects"])[264],validate=True)
    require(blob == b"f f\n", "unexpected source object")
    return blob[:1]


def prepare(root, source=False):
    if source:
        seed_calls(root, replay=False)
        source_bytes(root)
    else:
        seed(root)
    marker = root / ".installed-window-test"
    marker.write_bytes(b"triAI-test\n")
    marker.chmod(0o600)
    repo = root / "repo"
    env = dict(PATH="/usr/bin:/bin", HOME=str(root), GIT_CONFIG_NOSYSTEM="1",
               GIT_CONFIG_GLOBAL="/dev/null", GIT_TERMINAL_PROMPT="0")
    def git(*args):
        return subprocess.check_output(["/usr/bin/git", *args], cwd=root, env=env, timeout=15)
    git("init", "-b", "main", "repo")
    (repo / "atlas.cj").write_text('func main() { println("triAI") }\n', encoding="utf-8")
    git("-C", "repo", "add", "atlas.cj")
    git("-C", "repo", "-c", "user.email=fixture@example.invalid", "-c", "user.name=fixture",
        "commit", "-m", "fixture")
    git("-C", "repo", "branch", "dev")
    def snapshot():
        atlas = repo/"atlas.cj"
        require(not repo.is_symlink() and not (repo/".git").is_symlink() and
                {p.name for p in repo.iterdir()} == {".git", "atlas.cj"} and
                atlas.is_file() and not atlas.is_symlink(), "unexpected working tree")
        return (git("-C", "repo", "symbolic-ref", "HEAD"),
                git("-C", "repo", "show-ref"), git("-C", "repo", "status", "--porcelain"),
                atlas.read_bytes(), atlas.stat().st_mode, git("-C", "repo", "ls-files", "--stage", "-v"))
    return repo, snapshot


def desktop_pid(stream):
    deadline = time.monotonic() + 35
    # readline would block on a partial message even after select succeeded.
    data = bytearray()
    while data.count(b"\n") < 2:
        remaining = deadline-time.monotonic()
        require(remaining > 0 and select.select([stream], [], [], remaining)[0], "host startup timeout")
        part = os.read(stream.fileno(), 1)
        require(part and len(data) < 64, "truncated or oversized host readiness message")
        data.extend(part)
    match = re.fullmatch(rb"READY\nDESKTOP_PID=([1-9][0-9]{0,9})\n", data)
    require(match and 1 < int(match[1]) < 2**31, "invalid test window PID")
    return int(match[1])


def target(host, pid, desktop):
    proc = Path("/proc")/str(pid)
    status = (proc/"status").read_text(errors="replace")
    require(host.poll() is None and re.search(rf"(?m)^PPid:\s+{host.pid}$", status)
            and (proc/"exe").samefile(desktop), "unexpected desktop process")


def verify(receipt, pid, branches):
    expected = dict(observer="at-spi", pid=pid, workspace="w", release="a",
                    repository="r", branch="main", interval_seconds=60,
                    pause_observed=True, resume_observed=True,
                    reopened=True, returned_to_overview=True)
    if branches:
        expected["branches"] = dict(added="dev", profile="standard", dependencies="base",
                                    defaults=["main","dev","main"], untracked="dev")
    require(json.dumps(receipt, sort_keys=True) == json.dumps(expected, sort_keys=True),
            "unexpected repository probe receipt")


def verify_source(receipt, pid, handle, text, missing=False):
    expected = dict(observer="at-spi", pid=pid, workspace="w", release="a",
                    query='["a"]', caller="256", callee="259", site="258",
                    summary=dict(honey_id=handle, relation="R18", args=["257","258","259"], member=True),
                    source=dict(repository="r", offset=0, length=len(text),
                                sha256=hashlib.sha256(text).hexdigest(), closed=True),
                    returned=["calls","search","overview"])
    if missing:
        expected["source"]["recovered"] = True
    require(json.dumps(receipt,sort_keys=True) == json.dumps(expected,sort_keys=True),
            "unexpected source probe receipt")


@contextmanager
def missing_object(root):
    # Service::open uses STORE/objects, and Archive::read gets the object's
    # lowercase content key directly there. Never touch the sync destinations.
    original = b"f f\n"
    directory = root/"objects"
    path = directory/hashlib.sha256(original).hexdigest()
    require(root.resolve() == root and not directory.is_symlink() and
            directory.is_dir() and not path.is_symlink() and path.is_file()
            and path.stat().st_nlink == 1 and path.read_bytes() == original,
            "invalid call-site archive object")
    identity = path.stat()
    with tempfile.TemporaryDirectory(dir=root, prefix="held-") as temp:
        held = Path(temp)/path.name
        path.rename(held)
        try:
            yield
        finally:
            # A background writer recreating the missing entry is a failure,
            # even though the fixture's original bytes must still be restored.
            unexpected = os.path.lexists(path)
            held.replace(path)
            require(not unexpected and os.path.samestat(identity,path.stat())
                    and path.read_bytes() == original, "archive object changed during recovery")


def recovery_probe(command, root):
    deadline = time.monotonic() + 90

    def remaining():
        seconds = deadline-time.monotonic()
        require(seconds > 0, "source recovery timeout")
        return seconds

    def expect(stream, message):
        # A truncated line or one wrong byte fails without waiting for EOF.
        for byte in message:
            require(select.select([stream],[],[],remaining())[0], "source recovery timeout")
            require(os.read(stream.fileno(),1) == bytes([byte]), "wrong source recovery event")

    with subprocess.Popen([*command,"--missing"], stdin=subprocess.PIPE,
                          stdout=subprocess.PIPE, bufsize=0) as probe:
        try:
            # Search and summary also load the archive via Native::read_prefix.
            expect(probe.stdout, b"READY\n")
            with missing_object(root):
                require(probe.stdin.write(b"REMOVED\n") == 8, "could not signal object removal")
                expect(probe.stdout, b"MISSING\n")
            require(probe.stdin.write(b"RESTORED\n") == 9, "could not signal object recovery")
            output, _ = probe.communicate(timeout=remaining())
            require(probe.returncode == 0, "source recovery probe failed")
            return output
        finally:
            if probe.poll() is None:
                probe.kill()
                probe.wait(timeout=10)


def observe(host, args, source_root=None):
    missing = getattr(args, "missing", False)
    require(not missing or source_root is not None, "--missing requires --source")
    pid = desktop_pid(host.stdout)
    fd = os.pidfd_open(pid)
    try:
        target(host, pid, args.desktop)
        extra = ["--branches"] if args.branches else []
        if source_root is not None:
            text = source_bytes(source_root)
            handle = verify_calls(source_root, host.pid, replay=False)
            require(handle == hashlib.sha256(b'["w","a","R18",[257,258,259]]').hexdigest(),
                    "unexpected call summary")
            extra = ["--source", text.decode("utf-8"), "--offset", "0", "--honey-id", handle]
        command = [sys.executable, "-I", "-B", args.probe, str(pid), *extra]
        if missing:
            output = recovery_probe(command, source_root)
        else:
            output = subprocess.check_output(command, stdin=subprocess.DEVNULL, timeout=90)
        require(not select.select([fd], [], [], 0)[0], "desktop exited during probe")
        target(host, pid, args.desktop)
        receipt = json.loads(output)
        if source_root is not None:
            verify_source(receipt, pid, handle, text, missing)
        else:
            verify(receipt, pid, args.branches)
        return receipt
    finally:
        os.close(fd)


@contextmanager
def supervised(host, snapshot, before):
    try:
        yield
    finally:
        try:
            host.stdin.close()
            require(host.wait(timeout=15) == 0, "test service failed to shut down")
        finally:
            try:
                # The fixture owns this session. Never send a signal to a reported desktop PID.
                if host.returncode is None:
                    try:
                        os.killpg(host.pid, signal.SIGKILL)
                    except ProcessLookupError:
                        pass
                    host.wait(timeout=10)
            finally:
                require(snapshot() == before, "working tree or refs changed")


def run(args):
    require(not getattr(args, "missing", False) or getattr(args, "source", False),
            "--missing requires --source")
    isolation()
    for name in ("host", "desktop", "reader"):
        setattr(args, name, trusted(getattr(args, name)))
    args.probe = trusted(args.probe, executable=False)
    env = {k: os.environ[k] for k in ("DISPLAY", "DBUS_SESSION_BUS_ADDRESS", "HOME",
                                      "XAUTHORITY", "LANG", "XDG_RUNTIME_DIR") if k in os.environ}
    require("DISPLAY" in env and "DBUS_SESSION_BUS_ADDRESS" in env, "missing private session")
    env["PATH"] = "/usr/bin:/bin"
    digest = hashlib.sha256(args.desktop.read_bytes()).hexdigest()
    with tempfile.TemporaryDirectory(prefix="repo-", dir="/tmp") as tmp:
        root = Path(tmp)
        repo, snapshot = prepare(root, args.source)
        before = snapshot()
        if args.daemon_libs:
            env["LD_LIBRARY_PATH"] = daemon_env(root, args.daemon_libs)["LD_LIBRARY_PATH"]
        with subprocess.Popen([args.host, root, args.reader, args.desktop, digest, repo,
                               *(["--source"] if args.source else [])],
                              stdin=subprocess.PIPE, stdout=subprocess.PIPE, bufsize=0,
                              cwd=root, env=env, start_new_session=True) as host:
            with supervised(host, snapshot, before):
                receipt = observe(host, args, root if args.source else None)
        if args.source:
            source_bytes(root)
            require(hashlib.sha256(args.desktop.read_bytes()).hexdigest() == digest, "desktop changed")
        print(json.dumps(receipt))


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    for name in ("host", "reader", "desktop", "probe"):
        parser.add_argument("--" + name, type=Path, required=True)
    parser.add_argument("--daemon-libs", type=Path)
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--branches", action="store_true")
    mode.add_argument("--source", action="store_true")
    parser.add_argument("--missing", action="store_true")
    run(parser.parse_args())
