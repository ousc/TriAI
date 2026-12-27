"""Check the pinned Windows x64 executable pair without building an installer.

On a Windows x64 MSVC host with LLVM llvm-readobj:
    python -B tools/release/windows_candidate.py --output C:\\work\\new-pair

By default only the diagnostic daemon runs. With --probe-startup it also
starts the restricted reader, closes input and verifies refusal without
sending a query. Neither mode installs, signs or authorizes the service.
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


def _diagnostic(root: Path, pin: str, probe_id=None) -> str:
    # Use a separate Cargo tree from the unpinned reader. The executable
    # must be this build's output, never a caller-provided daemon or path.
    target = root / "native"
    require(not os.path.lexists(target), "diagnostic target directory already exists")
    env = os.environ.copy()
    env["TRIAI_INSTALLED_READER_SHA256"] = pin
    env["TRIAI_READER_PROBE"] = "1"
    env.pop("TRIAI_WINDOWS_PROBE_ID", None)
    if probe_id:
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


def _profile_folder(api, security, actual, name, local):
    """Bind the SID's local folder to this run's newly created profile."""
    import ctypes as c
    from ctypes import wintypes as w

    kernel = c.WinDLL("kernel32.dll", winmode=0x800)
    ole = c.WinDLL("ole32.dll", winmode=0x800)
    convert = security.ConvertSidToStringSidW
    convert.argtypes, convert.restype = [c.c_void_p, c.POINTER(w.LPWSTR)], w.BOOL
    folder = api.GetAppContainerFolderPath
    folder.argtypes, folder.restype = [w.LPCWSTR, c.POINTER(w.LPWSTR)], w.LONG
    kernel.LocalFree.argtypes, kernel.LocalFree.restype = [c.c_void_p], c.c_void_p
    ole.CoTaskMemFree.argtypes, ole.CoTaskMemFree.restype = [c.c_void_p], None
    text, path = w.LPWSTR(), w.LPWSTR()
    try:
        require(convert(actual, c.byref(text)) and text, "control SID conversion failed")
        status = folder(text, c.byref(path))
        require(status == 0 and path and path.value, f"control folder lookup failed: {status}")
        reported = Path(path.value)
    finally:
        if path:
            ole.CoTaskMemFree(path)
        if text:
            require(not kernel.LocalFree(text), "control SID string cleanup failed")

    require(local.is_absolute() and len(local.drive) == 2 and ".." not in local.parts,
            "invalid control local directory")
    profile = local / "Packages" / name
    private = profile / "AC"
    require(reported in (profile, private), "control folder outside the new profile")
    # Use the exact local folder returned by Windows. The AC subdirectory
    # may not yet exist on a profile that has never started a process.
    return reported


def _folder_identity(folder):
    # Reject junctions before inspecting their children. Only compare identities:
    # the system can legitimately change last-write times during the probe.
    return tuple(snapshot(part, folder=True)[:2] for part in (*reversed(folder.parents), folder))


def _profile_control(output, probe_id, daemon, pin):
    """Hosted VM only. A control never replaces the failed startup result."""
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
    pair = output / "pair"
    host, reader = pair / "triai-daemon.exe", pair / "triai-reader.exe"
    files = {host.name, reader.name}
    before = _stage_snapshot(pair, files)
    require(digest(host) == daemon and digest(reader) == pin, "changed probe pair")
    status = create(name, name, name, None, 0, c.byref(actual))
    # Never adopt or delete an existing profile.
    require(status == 0, f"isolated control creation failed: {status}")
    try:
        require(actual and derive(name, c.byref(expected)) == 0 and expected
                and security.EqualSid(actual, expected), "control identity mismatch")
        system = Path(os.environ["SystemRoot"])
        require(system.is_absolute(), "missing system directory")
        # The host's Windows profile APIs need the user's known folders.
        folders = {key: os.environ[key] for key in ("USERPROFILE", "LOCALAPPDATA", "APPDATA")}
        require(all(Path(path).is_absolute() for path in folders.values()),
                "invalid hosted profile folders")
        private = _profile_folder(api, security, actual, name, Path(folders["LOCALAPPDATA"]))
        identity = _folder_identity(private)
        env = {"SystemRoot": str(system), "PATH": str(system / "System32"), **folders,
               "TEMP": str(private), "TMP": str(private)}
        for label in ("B", "C"):
            if label == "C":
                # The diagnostic host builds its own allowlisted child environment.
                env["TRIAPROBE_FOLDER"] = str(private)
            require(_folder_identity(private) == identity, "changed control folder")
            print(f"Windows reader: profile control {label}, empty input", flush=True)
            result = subprocess.run([host, "--verify-reader-startup"], cwd=pair, env=env,
                                    stdin=subprocess.DEVNULL, close_fds=True, timeout=30, check=False)
            require(before == _stage_snapshot(pair, files) and digest(host) == daemon
                    and digest(reader) == pin, "changed control pair")
            require(_folder_identity(private) == identity, "changed control folder")
            print(f"Windows reader: profile control {label} exit", result.returncode, flush=True)
            if result.returncode == 0:
                break
    finally:
        for item in (actual, expected):
            if item:
                security.FreeSid(item)
        for delay in (0, 0.2, 1):
            time.sleep(delay)
            status = delete(name)
            if status == 0:
                break
        require(status == 0, f"isolated control cleanup failed: {status}")
        print("Windows reader: temporary profile removed", flush=True)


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
    daemon = _diagnostic(output, pin, probe_id)
    try:
        _windows_pair(output, TARGET, {DAEMON: {"sha256": daemon}}, pin,
                      probe_startup=probe_startup)
    except subprocess.CalledProcessError as error:
        if probe_id and error.cmd[-1] == "--verify-reader-startup":
            try:
                _profile_control(output, probe_id, daemon, pin)
            except Exception as control_error:
                raise error from control_error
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
    except (OSError, KeyError, ValueError, TypeError, subprocess.SubprocessError) as error:
        parser.exit(1, f"Windows candidate failed: {error}\n")
