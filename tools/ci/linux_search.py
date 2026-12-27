"""Exercise a trusted production desktop against a fresh test-only service pair.

Run as a normal user in an already isolated Linux network namespace (lo only).
Requires readelf and the linux_connected.py AT-SPI/Xvfb stack including libXtst.

  /usr/bin/python3 -I -B tools/ci/linux_search.py --desktop /path/to/triai-desktop \
      --reader /path/to/triai-reader --daemon /path/to/triai-daemon

Use --probe /tmp/linux_connected.py with its sibling linux_window.py if staged
separately. --daemon-libs /tmp/libs selects a trusted test runtime for the daemon
only. This smoke test never approves the programs or libraries for distribution.
"""
import argparse
import json
import os
from pathlib import Path
import select
import shutil
import signal
import socket
import struct
import subprocess
import sys
import tempfile

HERE = Path(__file__).resolve().parent
DEFAULT_PROBE = HERE.parent.parent/"apps/desktop/e2e/native/linux_connected.py"
sys.path.insert(0, str(HERE))
sys.path.insert(0, str(HERE.parent/"release/linux"))
from service_pair import HELLO, exchange, require, seed
from pair_preflight import PURE, inspect, sha


def isolation():
    require(sys.platform == "linux" and os.getuid() != 0 and os.geteuid() != 0,
            "expected unprivileged Linux")
    require({name for _, name in socket.if_nameindex()} == {"lo"}, "expected loopback only")


def trusted(path, executable=True):
    require(path.is_file() and not path.is_symlink() and
            (not executable or os.access(path, os.X_OK)), "missing or redirected input: "+path.name)
    return path.resolve(strict=True)


def daemon_env(root, libs):
    env = {"TRIAI_STORE":str(root), "TRIAI_WORKSPACE":"w"}
    if libs is not None:
        require(libs.is_absolute() and libs.is_dir() and not libs.is_symlink() and
                libs.resolve() == libs and not any(c in str(libs) for c in ":;$\n\r"),
                "expected one absolute daemon library directory")
        env["LD_LIBRARY_PATH"] = str(libs)
    return env


def ready(daemon, root):
    readable, _, _ = select.select([daemon.stdout], [], [], 45)
    require(readable and os.read(daemon.stdout.fileno(), 6) == b"READY\n", "daemon not ready")
    with socket.socket(socket.AF_UNIX) as client:
        client.settimeout(15)
        client.connect(str(root/".triai-ipc/local.sock"))
        peer = client.getsockopt(socket.SOL_SOCKET, socket.SO_PEERCRED, 12)
        pid, uid, _ = struct.unpack("3i", peer)
        require(pid == daemon.pid and uid == os.geteuid(), "wrong local service")
        with client.makefile("rwb") as stream:
            require(exchange(stream, HELLO) == HELLO, "wrong protocol")
            reply = exchange(stream, dict(id="ctx", op="context", args={}))
            ctx = reply["result"]
            require(reply["id"] == "ctx" and ctx["workspace"] == "w" and
                    ctx["release"] == "a" and ctx["rule_version"] == "triai/1", "wrong seed")


def verify(observed, desktop_sha):
    expected = dict(binary_sha256=desktop_sha, window="visible", page="overview",
                    workspace="w", release="a", rule_version="triai/1",
                    service="connected", observer="at-spi")
    require(all(observed.get(k) == v for k,v in expected.items()), "wrong window or snapshot")
    search = observed["search"]
    require(search["query"] == '["a"]' and search["kind"] == "symbol" and
            search["entity"] == "256" and search["source"] == "exact" and
            search["returned_to_overview"] is True, "missing exact result or return to overview")


def run(args):
    isolation()
    probe = trusted(args.probe, False)
    trusted(probe.with_name("linux_window.py"), False)
    programs = {"triai-desktop":trusted(args.desktop), "triai-reader":trusted(args.reader),
                "triai-daemon":trusted(args.daemon)}
    require(len(set(programs.values())) == 3, "distinct executables required")
    digests = {name:sha(path) for name,path in programs.items()}
    with tempfile.TemporaryDirectory(prefix="tri-search-", dir="/tmp") as tmp:
        root = Path(tmp)
        for name in ("triai-reader", "triai-daemon"):
            shutil.copyfile(programs[name], root/name)
            (root/name).chmod(0o700)
            require(sha(root/name) == digests[name], "changed executable")
        reader = inspect(root/"triai-reader", True)
        require(set(reader.dependencies) <= PURE, "reader linked to non-system runtime")
        seed(root)
        with subprocess.Popen([root/"triai-daemon"], cwd="/", env=daemon_env(root, args.daemon_libs),
                              stdin=subprocess.DEVNULL, stdout=subprocess.PIPE,
                              start_new_session=True) as daemon:
            try:
                ready(daemon, root)
                output = subprocess.check_output(
                    ["/usr/bin/python3", "-I", "-B", probe, programs["triai-desktop"], "a", "--search"],
                    cwd="/", env=daemon_env(root, None), stdin=subprocess.DEVNULL, timeout=80)
                observed = json.loads(output)
                verify(observed, digests["triai-desktop"])
                require(daemon.poll() is None, "service exited during search")
            finally:
                try:
                    os.killpg(daemon.pid, signal.SIGKILL)
                except ProcessLookupError:
                    pass
                daemon.wait(timeout=10)
    return dict(scope="test-only", programs=digests, daemon_library_override=args.daemon_libs is not None,
                observation=observed)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    for flag in ("desktop", "reader", "daemon"):
        parser.add_argument("--"+flag, type=Path, required=True)
    parser.add_argument("--probe", type=Path, default=DEFAULT_PROBE)
    parser.add_argument("--daemon-libs", type=Path)
    print(json.dumps(run(parser.parse_args()), sort_keys=True))
