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
import shutil
import subprocess

from internal_build import REPO, _windows_pair, _windows_reader, write
from internal_archives import require
from stage_bundle import _stage_snapshot, binary
from verify_artifacts import digest, snapshot

TARGET = "x86_64-pc-windows-msvc"
DAEMON = "triai-daemon"


def _diagnostic(root: Path, pin: str, *, hosted=False) -> str:
    # Use a separate Cargo tree from the unpinned reader. The executable
    # must be this build's output, never a caller-provided daemon or path.
    target = root / "native"
    require(not os.path.lexists(target), "diagnostic target directory already exists")
    env = os.environ.copy()
    env["TRIAI_INSTALLED_READER_SHA256"] = pin
    env["TRIAI_READER_PROBE"] = "1"
    env.pop("TRIAI_WINDOWS_ENV_PROBE", None)
    if hosted:
        env["TRIAI_WINDOWS_ENV_PROBE"] = "1"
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
    daemon = _diagnostic(output, pin, hosted=hosted)
    if hosted:
        print("Windows reader: fresh SID, no profile, fixed system folders", flush=True)
    _windows_pair(output, TARGET, {DAEMON: {"sha256": daemon}}, pin,
                  probe_startup=probe_startup)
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
