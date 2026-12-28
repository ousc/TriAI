"""Read-only preflight for an external signed reader and its pre-sign daemon.

Run on the matching native Mac in a clean checkout before starting packaging.
Supply the three record hashes independently from the protected controller.
Reads the actual Mach-O files and checks the reader signature. Never executes
either candidate, stages files, grants access or replaces a runtime check.

python3 -I -B tools/release/macos/pair_inputs.py "$READER" "$DAEMON" \
    --build "$BUILD" --build-sha256 "$BUILD_SHA256" \
    --pin "$PIN" --pin-sha256 "$PIN_SHA256" \
    --comparison "$COMPARISON" --comparison-sha256 "$COMPARISON_SHA256" \
    --team "$TEAM" --target "$TARGET" --commit "$COMMIT" --version "$VERSION"
"""
import argparse
import json
from pathlib import Path
import struct
import subprocess
import sys

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from macos.assemble import _native
from macos.host_preflight import SYSTEM, clean_suffix, inspect_image
from sign.macos.build_daemon import ROOT, checkout, verify_comparison, verify_reader
from sign.macos.inspect_bundle import trusted
from sign.macos.reader_pin import TARGETS
from sign.macos.sign_reader import canonical
from sign.platform_common import fields, require, sha
from verify_artifacts import digest, snapshot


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


def _lock(commit, source):
    env = {"PATH": "/usr/bin:/bin", "LC_ALL": "C"}
    if source is None:
        return checkout(commit, env)
    # The installer checkout contains ignored pnpm dependencies. Require the
    # clean source mirror in addition to checking the actual builder checkout.
    canonical(source)
    require(source != ROOT and ROOT not in source.parents and source not in ROOT.parents
            and (source / ".git").is_dir() and not (source / ".git").is_symlink(),
            "independent source checkout required")
    lock = checkout(commit, env, root=source)

    def git(*args):
        return subprocess.check_output(["/usr/bin/git", "--no-optional-locks", *args],
                                       cwd=ROOT, env=env, stdin=subprocess.DEVNULL, timeout=60)

    require(git("rev-parse", "HEAD").strip() == commit.encode()
            and not git("status", "--porcelain=v1", "--untracked-files=all")
            and digest(ROOT / "Cargo.lock") == lock
            and digest(ROOT / "Cargo.toml") == digest(source / "Cargo.toml"),
            "installer checkout differs from approved sources")
    return lock


def verify_pair_inputs(reader, daemon, *, build, build_sha256, pin, pin_sha256,
                       comparison, comparison_sha256, team, target, commit, version,
                       source=None):
    _native(target)
    sources = (reader, daemon, build, pin, comparison)

    def stamps():
        for path in sources:
            canonical(path)
            require(ROOT not in path.parents, "external pair inputs required")
        result = tuple(snapshot(path) for path in sources)
        require(len({stamp[:2] for stamp in result}) == len(sources), "reused pair input")
        return result

    before = stamps()
    lock = _lock(commit, source)
    record = trusted(build, sha(build_sha256))
    fields(record, ["schema", "target", "commit", "lock_sha256", "daemon_sha256",
                    "reader", "pin_sha256", "comparison_sha256", "protocol"])
    require(record["schema"] == "triai-daemon-build/2" and record["protocol"] == "request-v1"
            and record["target"] == target and record["commit"] == commit
            and record["lock_sha256"] == lock and record["pin_sha256"] == sha(pin_sha256)
            and record["comparison_sha256"] == sha(comparison_sha256),
            "daemon build does not match the approved inputs")
    signed, _ = verify_reader(reader, pin, pin_sha256, team, target)
    require(signed == record["reader"] and signed["sha256"] != sha(record["daemon_sha256"]),
            "signed reader does not match the daemon")
    compared, _ = verify_comparison(comparison, comparison_sha256, signed, commit, lock)
    require(compared["version"] == version and compared["protocol"] == record["protocol"],
            "comparison is for a different version or protocol")
    check_program(reader, target, signed["sha256"])
    check_program(daemon, target, record["daemon_sha256"])
    require(_lock(commit, source) == lock and digest(build) == build_sha256
            and digest(pin) == pin_sha256 and digest(comparison) == comparison_sha256
            and digest(reader) == signed["sha256"] and digest(daemon) == record["daemon_sha256"]
            and stamps() == before, "pair inputs changed during preflight")
    return dict(scope="macos-external-pair-inputs", static_only=True, target=target,
                commit=commit, version=version, protocol=record["protocol"], lock_sha256=lock,
                team=team, reader_sha256=signed["sha256"], daemon_sha256=record["daemon_sha256"],
                build_sha256=build_sha256, pin_sha256=pin_sha256, comparison_sha256=comparison_sha256,
                runtime_checked=False, isolation_checked=False, release_authorized=False)


def main():
    parser = argparse.ArgumentParser(description=__doc__, allow_abbrev=False)
    parser.add_argument("reader", type=Path)
    parser.add_argument("daemon", type=Path)
    for key in ("build", "pin", "comparison"):
        parser.add_argument("--" + key, required=True, type=Path)
        parser.add_argument("--" + key + "-sha256", required=True)
    parser.add_argument("--target", required=True, choices=TARGETS.values())
    for key in ("team", "commit", "version"):
        parser.add_argument("--" + key, required=True)
    try:
        result = verify_pair_inputs(**vars(parser.parse_args()))
    except (OSError, ValueError, KeyError, TypeError, RuntimeError, struct.error,
            subprocess.SubprocessError):
        print("macOS external pair inputs rejected.", file=sys.stderr)
        return 3
    print(json.dumps(result, sort_keys=True, separators=(",", ":")))
    return 0


if __name__ == "__main__":
    sys.exit(main())
