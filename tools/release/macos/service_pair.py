"""Use the ordinary read service before admitting a pinned pair to the installer.

TRIAI_MAC_PAIR_ROOT is a private directory provisioned by the protected builder.
It contains a clean source/ checkout, the two programs, daemon-build.json,
reader-pin.json, comparison.json and a canonical initial.json. Supply the
approvals separately. Never obtain an approval digest from the files themselves.
"""
import json
import os
from pathlib import Path
import select
import shutil
import signal
import stat
import subprocess
import tempfile
import time

from macos.pair_inputs import ROOT, verify_pair_inputs
from sign.macos.sign_reader import canonical
from sign.platform_common import require, sha, text
from verify_artifacts import digest, snapshot


def _copy(source, destination, mode, expected):
    canonical(source)
    stamp = snapshot(source)
    with source.open("rb") as src, destination.open("xb") as dst:
        os.fchmod(dst.fileno(), mode)
        shutil.copyfileobj(src, dst)
    require(digest(destination) == expected and snapshot(source) == stamp,
            "pair input changed during transfer")


def _serve(folder, store, workspace):
    env = {"TRIAI_STORE": str(store), "TRIAI_WORKSPACE": workspace,
           "TRIAI_OWNER_PID": str(os.getpid())}
    with subprocess.Popen([folder / "triai-daemon"], cwd=folder, env=env,
                          stdin=subprocess.DEVNULL, stdout=subprocess.PIPE,
                          stderr=subprocess.DEVNULL, close_fds=True,
                          start_new_session=True) as child:
        try:
            # With a nonempty approved release the daemon only emits READY
            # after Service::check_worker obtains an authorized context result.
            deadline = time.monotonic() + 60
            banner = bytearray()
            while len(banner) < 6:
                remaining = deadline - time.monotonic()
                require(remaining > 0 and select.select([child.stdout], [], [], remaining)[0],
                        "macOS service startup timed out")
                part = os.read(child.stdout.fileno(), 7 - len(banner))
                require(part, "macOS service refused the isolated reader or release")
                banner.extend(part)
            require(banner == b"READY\n" and child.poll() is None,
                    "macOS read service did not become ready")
        finally:
            if child.returncode is None:
                try:
                    os.killpg(child.pid, signal.SIGKILL)
                except ProcessLookupError:
                    pass
            child.wait(timeout=10)


def approved(target, info, *, activate=False):
    env = os.environ
    root = Path(env["TRIAI_MAC_PAIR_ROOT"])
    canonical(root)
    mode = root.stat()
    require(os.geteuid() != 0 and stat.S_ISDIR(mode.st_mode)
            and mode.st_uid == os.geteuid() and stat.S_IMODE(mode.st_mode) == 0o700
            and root != ROOT and ROOT not in root.parents, "private external pair required")
    policy = dict(source=root / "source", target=target, commit=info["commit"],
                  version=info["version"], team=env["TRIAI_MAC_TEAM"],
                  build=root / "daemon-build.json", build_sha256=env["TRIAI_MAC_BUILD_SHA256"],
                  pin=root / "reader-pin.json", pin_sha256=env["TRIAI_MAC_PIN_SHA256"],
                  comparison=root / "comparison.json",
                  comparison_sha256=env["TRIAI_MAC_COMPARISON_SHA256"])
    workspace = text(env["TRIAI_MAC_WORKSPACE"])
    release = text(env["TRIAI_MAC_RELEASE"])
    expected = sha(env["TRIAI_MAC_INITIAL_SHA256"])
    initial = root / "initial.json"
    canonical(initial)
    before = snapshot(initial)
    require(0 < before[2] <= 64 << 20 and initial.stat().st_nlink == 1
            and digest(initial) == expected and snapshot(initial) == before,
            "approved canonical release required")
    reader, daemon = root / "triai-reader", root / "triai-daemon"
    record = verify_pair_inputs(reader, daemon, **policy)
    if not activate:
        return
    # Keep sockaddr_un short and use a fresh private store. No data, policy
    # or activation state from this launch is distributed with the app.
    with tempfile.TemporaryDirectory(prefix="triai-", dir="/private/tmp") as private:
        folder = Path(private) / "triAI.app/Contents/MacOS"
        folder.mkdir(parents=True, mode=0o700)
        store = Path(private) / "store"
        store.mkdir(mode=0o700)
        _copy(initial, store / "initial.json", 0o600, expected)
        with (store / "policy.json").open("x", encoding="utf-8") as out:
            os.fchmod(out.fileno(), 0o600)
            json.dump(dict(workspace=workspace, replay=False, approved={release: expected}), out)
        _copy(reader, folder / reader.name, 0o500, record["reader_sha256"])
        _copy(daemon, folder / daemon.name, 0o500, record["daemon_sha256"])

        def checked():
            pair = (folder / reader.name, folder / daemon.name)
            require(set(folder.iterdir()) == set(pair)
                    and verify_pair_inputs(*pair, **policy) == record,
                    "service pair differs from approval")
            return (snapshot(folder, folder=True), *(snapshot(p) for p in pair))

        staged = checked()
        _serve(folder, store, workspace)
        require(checked() == staged and snapshot(initial) == before
                and verify_pair_inputs(reader, daemon, **policy) == record,
                "macOS service inputs changed during activation")
    return reader, daemon, {"triai-reader": record["reader_sha256"],
                            "triai-daemon": record["daemon_sha256"]}
