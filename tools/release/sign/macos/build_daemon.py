"""Build only the macOS daemon against an independently approved signed reader.

Requires a trusted clean checkout and pre-provisioned offline toolchain. Does
not run either program, sign anything, or approve the pair for production.
"""
import argparse
import json
import os
from pathlib import Path
import re
import shutil
import stat
import struct
import subprocess
import sys
import tempfile
import time
try:
    import tomllib
except ModuleNotFoundError:
    import tomli as tomllib

RELEASE = Path(__file__).resolve().parents[2]
ROOT = RELEASE.parents[1]
sys.path[:0] = [str(RELEASE), str(ROOT / "tools/ci")]
from macos.assemble import _native
from macos.host_preflight import inspect_image
from resources.inventory import check_native_ssl
from native_deps import check_isolated_archive, check_source, isolation_toolchain, mac_static_ssl
from sign.macos.inspect_bundle import trusted
from sign.macos.reader_pin import TARGETS, reader_pin
from sign.macos.sign_reader import canonical
from sign.platform_common import fields, require, sha, text
from verify_artifacts import check_commit, digest, snapshot


def verify_reader(reader, pin, pin_sha256, team, target):
    canonical(reader)
    canonical(pin)
    before = (snapshot(reader), snapshot(pin))
    approved = trusted(pin, sha(pin_sha256))
    observed = reader_pin(reader, team, target)
    require(approved == observed and before == (snapshot(reader), snapshot(pin)),
            "reader does not match independent approval")
    return observed, before


def checkout(commit, env, *, root=ROOT):
    check_commit(commit)

    def git(*args):
        return subprocess.check_output(
            ["/usr/bin/git", "--no-optional-locks", *args], cwd=root,
            stdin=subprocess.DEVNULL, env=env, timeout=60,
        )

    require(git("rev-parse", "HEAD").strip() == commit.encode()
            and not git("status", "--porcelain=v1", "--untracked-files=all", "--ignored"),
            "expected a clean, dedicated checkout of the approved commit")
    return digest(root / "Cargo.lock")


def verify_comparison(path, expected_sha256, signed, commit, lock):
    canonical(path)
    before = snapshot(path)
    record = trusted(path, sha(expected_sha256))
    fields(record, ["scope", "protocol", "candidate_sha256", "cargo_lock", "team", "target",
                    "commit", "version", "approval_sha256", "before_sha256", "after_sha256",
                    "developer_id_sha256", "timestamp_unix", "hardened_runtime"])
    for key in ("candidate_sha256", "cargo_lock", "approval_sha256", "before_sha256",
                "after_sha256", "developer_id_sha256"):
        sha(record[key])
    check_commit(record["commit"])
    manifest = tomllib.loads((ROOT / "Cargo.toml").read_text(encoding="utf-8"))
    require(record["scope"] == "reader-signature-comparison"
            and record["protocol"] == "request-v1"
            and record["cargo_lock"] == lock and record["commit"] == commit
            and re.fullmatch(r"[0-9]+\.[0-9]+\.[0-9]+", text(record["version"]))
            and record["version"] == manifest["workspace"]["package"]["version"]
            and record["team"] == signed["team"] and record["target"] == signed["target"]
            and record["before_sha256"] != record["after_sha256"]
            and record["after_sha256"] == signed["sha256"]
            and record["hardened_runtime"] is True
            and type(record["timestamp_unix"]) is int
            and 978307200 < record["timestamp_unix"] <= time.time(),
            "approved comparison does not match the signed protocol reader and checkout")
    require(snapshot(path) == before, "reader comparison changed")
    return record, before


def build(reader, pin, pin_sha256, team, target, commit, output, review, comparison, comparison_sha256):
    _native(target)
    canonical(review)
    require(ROOT not in review.parents and review != ROOT, "keep approval outside checkout")
    canonical(output.parent)
    parent = output.parent.stat()
    require(output.name == "triai-daemon" and ROOT not in output.parents
            and parent.st_uid == os.geteuid() and stat.S_IMODE(parent.st_mode) == 0o700
            and not output.is_symlink() and not output.exists(), "private fresh destination required")
    approved = verify_reader(reader, pin, pin_sha256, team, target)
    record = approved[0]
    # No inherited signing, reader, linker, Cargo feature or database overrides.
    env = {k: os.environ[k] for k in ("PATH", "HOME", "CARGO_HOME", "RUSTUP_HOME")
           if k in os.environ}
    env.update(LC_ALL="C", MACOSX_DEPLOYMENT_TARGET="14.0", CARGO_NET_OFFLINE="true",
               LBUG_BUILD_FROM_SOURCE="1", CMAKE_TOOLCHAIN_FILE=isolation_toolchain(),
               CARGO_BUILD_JOBS="2", TRIAI_COMMIT=commit,
               TRIAI_MAC_READER_TEAM=record["team"], TRIAI_MAC_READER_CDHASH=record["cdhash"],
               TRIAI_INSTALLED_READER_SHA256=record["sha256"])
    lock = checkout(commit, env)
    compared = verify_comparison(comparison, comparison_sha256, record, commit, lock)
    host = subprocess.check_output(["rustc", "-vV"], cwd=ROOT, env=env,
                                   stdin=subprocess.DEVNULL, timeout=30, text=True)
    require("host: " + target in host.splitlines(), "native Rust host required")
    with tempfile.TemporaryDirectory(prefix="daemon-", dir=output.parent) as tmp:
        base = Path(tmp)
        prefix = "/opt/homebrew" if target == "aarch64-apple-darwin" else "/usr/local"
        ssl_root = mac_static_ssl(Path(prefix) / "opt/openssl@3", base / "openssl")
        origin = (Path(prefix) / "opt/openssl@3").resolve(strict=True)
        check_native_ssl(review, target, origin, Path(ssl_root))
        env.update(OPENSSL_DIR=ssl_root, OPENSSL_ROOT_DIR=ssl_root)
        env["CARGO_TARGET_DIR"] = str(base / "build")
        options = ["--locked", "--offline", "--target", target, "-p", "triai-daemon",
                   "--no-default-features", "--features", "native,repository-sync,search-text"]
        tree = subprocess.check_output(["cargo", "tree", *options, "-e", "features", "-i", "lbug"],
                                       cwd=ROOT, env=env, stdin=subprocess.DEVNULL,
                                       timeout=120, text=True)
        check_source(target, (ROOT / "Cargo.lock").read_text(encoding="utf-8"), tree, env)
        subprocess.run(["cargo", "build", *options, "--release", "--bin", "triai-daemon"],
                       cwd=ROOT, env=env, stdin=subprocess.DEVNULL, stdout=sys.stderr,
                       check=True, timeout=7200)
        check_native_ssl(review, target, origin, Path(ssl_root))
        program = base / "build" / target / "release/triai-daemon"
        check_isolated_archive(program.parent, target)
        canonical(program)
        before = snapshot(program)
        image = inspect_image(program, target, 14 << 16)
        require(image["kind"] == "executable" and image["sha256"] != record["sha256"]
                and not program.stat().st_mode & 0o6022, "invalid daemon image")
        # Cargo may hard-link its binary into deps/. Stage a separate inode;
        # publish it atomically without replacing an existing destination.
        candidate = base / "triai-daemon"
        with program.open("rb") as source, candidate.open("xb") as dest:
            shutil.copyfileobj(source, dest)
        candidate.chmod(0o700)
        require(snapshot(program) == before and digest(candidate) == image["sha256"]
                and checkout(commit, env) == lock
                and verify_reader(reader, pin, pin_sha256, team, target) == approved
                and verify_comparison(comparison, comparison_sha256, record, commit, lock) == compared,
                "build inputs changed")
        os.link(candidate, output, follow_symlinks=False)
    after = snapshot(output)
    require(output.stat().st_nlink == 1 and digest(output) == image["sha256"]
            and snapshot(output) == after,
            "changed daemon output")
    return dict(schema="triai-daemon-build/2", target=target, commit=commit, lock_sha256=lock,
                comparison_sha256=comparison_sha256, protocol=compared[0]["protocol"],
                daemon_sha256=image["sha256"], reader=record, pin_sha256=pin_sha256)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("reader", type=Path)
    parser.add_argument("--review", type=Path, required=True)
    parser.add_argument("--pin", required=True, type=Path)
    parser.add_argument("--pin-sha256", required=True)
    parser.add_argument("--comparison", required=True, type=Path)
    parser.add_argument("--comparison-sha256", required=True)
    parser.add_argument("--team", required=True)
    parser.add_argument("--target", required=True, choices=TARGETS.values())
    parser.add_argument("--commit", required=True)
    parser.add_argument("--output", required=True, type=Path)
    try:
        result = build(**vars(parser.parse_args()))
    except (OSError, ValueError, RuntimeError, struct.error, subprocess.SubprocessError) as error:
        print("macOS daemon build failed:", error, file=sys.stderr)
        return 3
    print(json.dumps(result, sort_keys=True, separators=(",", ":")))
    return 0


if __name__ == "__main__":
    sys.exit(main())
