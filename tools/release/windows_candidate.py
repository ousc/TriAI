"""Check the pinned Windows x64 executable pair without building an installer.

On a Windows x64 MSVC host with LLVM llvm-readobj:
    python -B tools/release/windows_candidate.py --output C:\\work\\new-pair

By default only the diagnostic daemon runs. With --probe-startup it also
starts the restricted reader, closes input and verifies refusal without
sending a query. Only the GitHub-hosted startup diagnostic compares a
failed launch with a temporary zero-capability profile for the same SID.
Neither mode installs, signs or authorizes the service.
"""
import argparse
import json
import os
from pathlib import Path
import secrets
import shutil
import subprocess
import time

from internal_build import REPO, _windows_pair, _windows_reader, write
from internal_archives import require
from stage_bundle import _stage_snapshot, binary
from verify_artifacts import digest, snapshot

TARGET = "x86_64-pc-windows-msvc"
DAEMON = "triai-daemon"


def _diagnostic(root: Path, pin: str, *, probe_id=None) -> str:
    # Use a separate Cargo tree from the unpinned reader. The executable
    # must be this build's output, never a caller-provided daemon or path.
    target = root / "native"
    require(not os.path.lexists(target), "diagnostic target directory already exists")
    env = os.environ.copy()
    env["TRIAI_INSTALLED_READER_SHA256"] = pin
    env["TRIAI_READER_PROBE"] = "1"
    env.pop("TRIAI_WINDOWS_ENV_PROBE", None)
    env.pop("TRIAI_WINDOWS_PROBE_ID", None)
    if probe_id is not None:
        env["TRIAI_WINDOWS_ENV_PROBE"] = "1"
        env["TRIAI_WINDOWS_PROBE_ID"] = probe_id
    result = subprocess.run(
        ["cargo", "build", "--release", "--locked", "--no-default-features",
         "-p", DAEMON, "--bin", DAEMON, "--target", TARGET, "--target-dir", target,
         "--message-format=json-render-diagnostics"],
        cwd=REPO, env=env, check=True, stdout=subprocess.PIPE,
    )
    executable = target / TARGET / "release" / (DAEMON + ".exe")
    found = finished = False
    for line in result.stdout.splitlines():
        require(not finished, "unexpected output after Cargo completion")
        event = json.loads(line)
        if event.get("reason") == "build-finished":
            require(event["success"] is True, "diagnostic build failed")
            finished = True
        elif event.get("reason") == "compiler-artifact":
            name = event["target"]["name"]
            require(name not in {"lbug", "lbug_sys", "ladybug"}
                    and not (name in {DAEMON, "triai_daemon", "triai_store"}
                             and "native" in event["features"]),
                    "unexpected native storage in diagnostic daemon")
            if name == DAEMON and event.get("executable"):
                require(not found and event["target"]["kind"] == ["bin"]
                        and Path(event["executable"]) == executable, "unexpected daemon artifact")
                found = True
    require(found and finished, "missing diagnostic daemon artifact")
    for directory in (target, target / TARGET, executable.parent):
        snapshot(directory, folder=True)
    before = snapshot(executable)
    binary(executable, TARGET)
    checksum = digest(executable)
    inputs = root / "inputs"
    inputs.mkdir()
    (inputs / "bin").mkdir()
    copy = inputs / "bin" / executable.name
    shutil.copyfile(executable, copy)
    _stage_snapshot(inputs, {"bin/" + executable.name})
    require(before == snapshot(executable) and checksum == digest(copy) != pin,
            "changed or reused diagnostic daemon")
    return checksum


def _profile_control(output: Path, daemon: str, pin: str, probe_id: str) -> None:
    """Keep both environment blocks identical to the failed empty-input probe."""
    import ctypes as c
    from ctypes import wintypes as w

    api = c.WinDLL("userenv.dll", winmode=0x800)  # LOAD_LIBRARY_SEARCH_SYSTEM32
    security = c.WinDLL("advapi32.dll", winmode=0x800)
    sid = c.c_void_p
    create = api.CreateAppContainerProfile
    create.argtypes = [w.LPCWSTR] * 3 + [c.c_void_p, w.DWORD, c.POINTER(sid)]
    create.restype = w.LONG
    delete = api.DeleteAppContainerProfile
    delete.argtypes, delete.restype = [w.LPCWSTR], w.LONG
    derive = api.DeriveAppContainerSidFromAppContainerName
    derive.argtypes, derive.restype = [w.LPCWSTR, c.POINTER(sid)], w.LONG
    security.EqualSid.argtypes, security.EqualSid.restype = [sid, sid], w.BOOL
    security.FreeSid.argtypes, security.FreeSid.restype = [sid], sid
    name = "triAI.reader." + probe_id
    actual, expected = sid(), sid()
    # Match internal_build._windows_pair exactly. No profile folders are
    # forwarded to the daemon or to the restricted reader.
    system = Path(os.environ["SystemRoot"])
    require(system.is_absolute(), "absolute Windows system directory required")
    env = {"SystemRoot": str(system), "PATH": str(system / "System32")}
    pair = output / "pair"
    host, reader = pair / "triai-daemon.exe", pair / "triai-reader.exe"
    names = {host.name, reader.name}
    before = _stage_snapshot(pair, names)
    require(digest(host) == daemon and digest(reader) == pin
            and _stage_snapshot(pair, names) == before, "changed control pair")
    status = create(name, name, name, None, 0, c.byref(actual))
    # Never adopt or delete a pre-existing profile.
    require(status == 0, f"profile creation failed: {status}")
    try:
        require(actual and derive(name, c.byref(expected)) == 0 and expected
                and security.EqualSid(actual, expected), "control identity mismatch")
        require(before == _stage_snapshot(pair, names) and digest(host) == daemon
                and digest(reader) == pin, "changed pair before control")
        print("Windows reader: same SID, temporary profile, fixed system folders, empty input",
              flush=True)
        started = time.monotonic()
        result = subprocess.run([host, "--verify-reader-startup"], cwd=pair, env=env,
                                stdin=subprocess.DEVNULL, close_fds=True, timeout=30, check=False)
        elapsed_ms = round((time.monotonic() - started) * 1000)
        require(_stage_snapshot(pair, names) == before and digest(host) == daemon
                and digest(reader) == pin and _stage_snapshot(pair, names) == before,
                "changed control pair")
        print("Windows reader: profile control exit", result.returncode,
              f"duration_ms={elapsed_ms} diagnostic_only=true", flush=True)
    finally:
        try:
            for item in (actual, expected):
                if item:
                    security.FreeSid(item)
        finally:
            for delay in (0, 0.2, 1):
                time.sleep(delay)
                status = delete(name)
                if status == 0:
                    break
            print("Windows reader: temporary profile cleanup HRESULT", status, flush=True)
            require(status == 0, "profile cleanup failed")


def build(output: Path, *, probe_startup=False) -> Path:
    require(os.name == "nt" and output.is_absolute() and len(output.drive) == 2
            and ".." not in output.parts, "absolute local Windows output directory required")
    # Do not resolve through a junction. Use a new directory for each attempt.
    for parent in reversed(output.parents):
        snapshot(parent, folder=True)
    output.mkdir()
    lock = digest(REPO / "Cargo.lock")
    pin = _windows_reader(output, TARGET)
    hosted = (probe_startup and os.environ.get("GITHUB_ACTIONS") == "true"
              and os.environ.get("RUNNER_ENVIRONMENT") == "github-hosted"
              and os.environ.get("GITHUB_WORKFLOW") == "Restricted reader startup")
    probe_id = secrets.token_hex(16) if hosted else None
    daemon = _diagnostic(output, pin, probe_id=probe_id)
    if hosted:
        print("Windows reader: fresh SID, no profile, fixed system folders, empty input", flush=True)
    try:
        _windows_pair(output, TARGET, {DAEMON: {"sha256": daemon}}, pin,
                      probe_startup=probe_startup)
    except subprocess.CalledProcessError as error:
        if probe_id is not None and error.cmd[-1] == "--verify-reader-startup":
            print("Windows reader: no-profile restricted startup failed",
                  f"exit={error.returncode}; ordinary user-authorized queries not exercised",
                  flush=True)
            try:
                _profile_control(output, daemon, pin, probe_id)
            except Exception as control_error:
                # Do not expose folder values or mask the original failure.
                print("Windows reader: profile control unavailable",
                      type(control_error).__name__, flush=True)
        raise
    require(digest(REPO / "Cargo.lock") == lock, "Cargo.lock changed during pairing")
    report = output / "windows-candidate.json"
    write(report, dict(schema="triai-windows-candidate/1", target=TARGET,
                       cargo_lock=lock, reader_sha256=pin, daemon_sha256=daemon,
                       pair_verified=True, reader_started=probe_startup, isolation_checked=False,
                       native_service=False, release_authorized=False))
    return report


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--output", type=Path, required=True, help="new absolute local directory")
    parser.add_argument("--probe-startup", action="store_true",
                        help="check restricted startup and refusal on empty input")
    args = parser.parse_args()
    try:
        print("Windows candidate diagnostic:", build(args.output, probe_startup=args.probe_startup))
    except subprocess.CalledProcessError as error:
        if error.cmd[-1] == "--verify-reader-startup":
            parser.exit(1, f"Windows candidate failed: --verify-reader-startup exit {error.returncode}\n")
        parser.exit(1, f"Windows candidate failed: {error}\n")
    except (OSError, KeyError, ValueError, TypeError, subprocess.SubprocessError) as error:
        parser.exit(1, f"Windows candidate failed: {error}\n")
