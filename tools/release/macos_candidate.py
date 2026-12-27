"""Non-release diagnostic for a preapproved native macOS daemon/reader pair.

On an isolated build host with no signing credentials, use canonical paths:

python3 -I -B tools/release/macos_candidate.py "$READER" "$DAEMON" \
    --build "$BUILD_JSON" --build-sha256 "$APPROVED_BUILD_SHA256" \
    --pin "$PIN" --pin-sha256 "$APPROVED_PIN_SHA256" --team "$TEAM" \
    --comparison "$COMPARISON" --comparison-sha256 "$APPROVED_COMPARISON_SHA256" \
    --target "$TARGET" --commit "$COMMIT" --version "$VERSION" --work "$PRIVATE_DIRECTORY"

All three record hashes must come independently from the trusted build controller.
Use a clean checkout and keep the inputs and work directory outside it.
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
from macos.pair_inputs import verify_pair_inputs
from sign.macos.reader_pin import TARGETS
from sign.macos.sign_reader import canonical
from sign.platform_common import require
from verify_artifacts import snapshot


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


def candidate(reader, daemon, build, build_sha256, pin, pin_sha256, team, target, commit, work,
              *, comparison, comparison_sha256, version):
    canonical(work)
    permissions = work.stat()
    require(stat.S_ISDIR(permissions.st_mode) and permissions.st_uid == os.geteuid()
            and stat.S_IMODE(permissions.st_mode) == 0o700, "private work directory required")
    policy = dict(build=build, build_sha256=build_sha256, pin=pin, pin_sha256=pin_sha256,
                  comparison=comparison, comparison_sha256=comparison_sha256,
                  team=team, target=target, commit=commit, version=version)
    sources = (reader, daemon, build, pin, comparison)
    original = tuple(map(snapshot, sources))
    approved = verify_pair_inputs(reader, daemon, **policy)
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
            program, host = folder / "triai-reader", folder / "triai-daemon"
            require(verify_pair_inputs(program, host, **policy) == approved
                    and tuple(map(snapshot, sources)) == original, "changed pair or approvals")
            return snapshot(folder, folder=True), snapshot(program), snapshot(host)

        staged = inspect_pair()
        probe(folder)
        require(inspect_pair() == staged, "candidate changed during probe")
    require(verify_pair_inputs(reader, daemon, **policy) == approved
            and tuple(map(snapshot, sources)) == original, "changed input")


def main():
    parser = argparse.ArgumentParser(description=__doc__, allow_abbrev=False)
    parser.add_argument("reader", type=Path)
    parser.add_argument("daemon", type=Path)
    parser.add_argument("--build", type=Path, required=True)
    parser.add_argument("--build-sha256", required=True)
    parser.add_argument("--pin", type=Path, required=True)
    parser.add_argument("--pin-sha256", required=True)
    parser.add_argument("--comparison", type=Path, required=True)
    parser.add_argument("--comparison-sha256", required=True)
    parser.add_argument("--version", required=True)
    parser.add_argument("--team", required=True)
    parser.add_argument("--target", choices=TARGETS.values(), required=True)
    parser.add_argument("--commit", required=True)
    parser.add_argument("--work", type=Path, required=True)
    try:
        candidate(**vars(parser.parse_args()))
    except (OSError, ValueError, KeyError, TypeError, RuntimeError, struct.error, subprocess.SubprocessError):
        print("macOS candidate reader diagnostic failed.", file=sys.stderr)
        return 3
    print("Candidate reader diagnostic passed. Production service not tested.", file=sys.stderr)
    return 0


if __name__ == "__main__":
    sys.exit(main())
