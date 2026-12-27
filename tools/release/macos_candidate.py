"""Non-release diagnostic for a preapproved native macOS daemon/reader pair.

On an isolated build host with no signing credentials, use canonical paths:

python3 -I -B tools/release/macos_candidate.py "$READER" "$DAEMON" \
    --build "$BUILD_JSON" --build-sha256 "$APPROVED_BUILD_SHA256" \
    --pin "$PIN" --pin-sha256 "$APPROVED_PIN_SHA256" --team "$TEAM" \
    --target "$TARGET" --commit "$COMMIT" --work "$PRIVATE_DIRECTORY"

Both record hashes must come independently from the trusted build controller.
The work directory must already be private (0700). Only the daemon's fixed
--verify-reader diagnostic is invoked. No store, service, approval or installer
is created. Success is not authorization to enable production reads.
"""
import argparse
import os
from pathlib import Path
import shutil
import signal
import stat
import struct
import subprocess
import sys
import tempfile

sys.path.insert(0, str(Path(__file__).resolve().parent))
from macos.assemble import _native
from macos.host_preflight import SYSTEM, clean_suffix, inspect_image
from sign.macos.build_daemon import ROOT, verify_reader
from sign.macos.inspect_bundle import trusted
from sign.macos.reader_pin import TARGETS
from sign.macos.sign_reader import canonical
from sign.platform_common import fields, require, sha
from verify_artifacts import check_commit, digest, snapshot


def check_program(path, target, expected):
    canonical(path)
    before = snapshot(path)
    mode = path.stat()
    require(mode.st_nlink == 1 and mode.st_mode & 0o100 and not mode.st_mode & 0o6022,
            "unsafe executable")
    image = inspect_image(path, target, 14 << 16)
    # The diagnostic has no provision for approving third-party dylibs.
    require(image["kind"] == "executable" and image["sha256"] == sha(expected)
            and not image["rpaths"] and all(name.startswith(SYSTEM) and clean_suffix(name[1:])
                                            for name in image["loads"])
            and snapshot(path) == before, "unexpected program or runtime dependency")
    return before


def probe(folder):
    # triai-daemon rejects any TRIAI_* variable and obtains its reader from
    # current_exe(), which requires the exact triAI.app/Contents/MacOS suffix.
    with subprocess.Popen(
        [folder / "triai-daemon", "--verify-reader"], cwd=folder, env={},
        stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL,
        close_fds=True, start_new_session=True,
    ) as child:
        try:
            child.wait(timeout=30)
        except BaseException:
            try:
                os.killpg(child.pid, signal.SIGKILL)
            except ProcessLookupError:
                pass
            raise
        # The diagnostic is silent on success. In particular, a normal
        # service READY banner must never be accepted as a successful probe.
        os.set_blocking(child.stdout.fileno(), False)
        require(child.returncode == 0 and os.read(child.stdout.fileno(), 1) == b"",
                "unexpected reader diagnostic result")


def candidate(reader, daemon, build, build_sha256, pin, pin_sha256, team, target, commit, work):
    _native(target)
    check_commit(commit)
    canonical(work)
    permissions = work.stat()
    require(stat.S_ISDIR(permissions.st_mode) and permissions.st_uid == os.geteuid()
            and stat.S_IMODE(permissions.st_mode) == 0o700, "private work directory required")
    canonical(build)
    build_stamp = snapshot(build)
    record = trusted(build, sha(build_sha256))
    fields(record, ["schema", "target", "commit", "lock_sha256", "daemon_sha256",
                    "reader", "pin_sha256", "comparison_sha256", "protocol"])
    sha(record["comparison_sha256"])
    require(record["schema"] == "triai-daemon-build/2" and record["protocol"] == "request-v1"
            and record["target"] == target
            and record["commit"] == commit and record["pin_sha256"] == sha(pin_sha256)
            and record["lock_sha256"] == digest(ROOT / "Cargo.lock"), "unmatched daemon build")
    approved = verify_reader(reader, pin, pin_sha256, team, target)
    require(record["reader"] == approved[0] and approved[0]["sha256"] != record["daemon_sha256"],
            "wrong reader binding")
    original = check_program(daemon, target, record["daemon_sha256"])
    with tempfile.TemporaryDirectory(prefix="pair-", dir=work) as scratch:
        folder = Path(scratch) / "triAI.app/Contents/MacOS"
        folder.mkdir(parents=True, mode=0o700)
        for source, name in ((daemon, "triai-daemon"), (reader, "triai-reader")):
            with source.open("rb") as src, (folder / name).open("xb") as dst:
                shutil.copyfileobj(src, dst)
            (folder / name).chmod(0o500)

        def inspect_pair():
            require({p.name for p in folder.iterdir()} == {"triai-reader", "triai-daemon"},
                    "unexpected candidate contents")
            program = folder / "triai-reader"
            checked = verify_reader(program, pin, pin_sha256, team, target)
            require(checked[0] == approved[0] and checked[1][1] == approved[1][1],
                    "changed staged reader or pin")
            return (snapshot(folder, folder=True),
                    check_program(program, target, approved[0]["sha256"]),
                    check_program(folder / "triai-daemon", target, record["daemon_sha256"]))

        staged = inspect_pair()
        probe(folder)
        require(inspect_pair() == staged, "candidate changed during probe")
    require(verify_reader(reader, pin, pin_sha256, team, target) == approved
            and check_program(daemon, target, record["daemon_sha256"]) == original
            and snapshot(build) == build_stamp and trusted(build, build_sha256) == record
            and digest(ROOT / "Cargo.lock") == record["lock_sha256"], "changed input")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("reader", type=Path)
    parser.add_argument("daemon", type=Path)
    parser.add_argument("--build", type=Path, required=True)
    parser.add_argument("--build-sha256", required=True)
    parser.add_argument("--pin", type=Path, required=True)
    parser.add_argument("--pin-sha256", required=True)
    parser.add_argument("--team", required=True)
    parser.add_argument("--target", choices=TARGETS.values(), required=True)
    parser.add_argument("--commit", required=True)
    parser.add_argument("--work", type=Path, required=True)
    try:
        candidate(**vars(parser.parse_args()))
    except (OSError, ValueError, RuntimeError, struct.error, subprocess.SubprocessError):
        print("macOS candidate reader diagnostic failed.", file=sys.stderr)
        return 3
    print("Candidate reader diagnostic passed. Production service not tested.", file=sys.stderr)
    return 0


if __name__ == "__main__":
    sys.exit(main())
