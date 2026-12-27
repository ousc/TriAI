"""Build an unsigned Windows x64 daemon bound to an approved, signed reader.

Run with Python 3.11+ (-I -B) in a clean, offline MSVC checkout with provisioned
Rust, Git, Ninja, CMake and vcpkg openssl:x64-windows-static-md. Use a new output file in a
private directory outside the checkout. The pin is an independent Authenticode verifier's
UTF-8 JSON receipt. Supply its approved raw SHA-256 and publisher separately.
This step never signs, executes the pair, or grants release approval.
"""
import argparse
from contextlib import ExitStack
from datetime import datetime, timezone
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile
try:
    import tomllib
except ModuleNotFoundError:
    import tomli as tomllib

RELEASE = Path(__file__).resolve().parents[2]
ROOT = RELEASE.parents[1]
sys.path[:0] = [str(RELEASE), str(ROOT / "tools/ci")]
from resources.inventory import check_native_ssl
from native_deps import check_isolated_archive, check_source, isolation_toolchain
from sign.platform_common import fields, require, text
from sign.windows.checks import TARGET
from stage_bundle import binary
from verify_artifacts import check_commit, digest, snapshot
from windows.verify_installed import Windows, checksum, document

FEATURES = "native,repository-sync,search-text"
READER = "triai-reader.exe"
DAEMON = "triai-daemon.exe"
OPENSSL_TRIPLET = "x64-windows-static-md"


def static_openssl(win, root):
    """Verify the release headers and reject COFF import libraries before Cargo."""
    win.validate(root)
    for name in ("ssl.h", "crypto.h", "opensslv.h"):
        header = root / "include/openssl" / name
        win.validate(header)
        require(snapshot(header)[2] > 0, f"empty OpenSSL header: {name}")
    require(re.search(rb"(?m)^[ \t]*#[ \t]*define[ \t]+OPENSSL_VERSION_MAJOR[ \t]+3\b",
                      (root / "include/openssl/opensslv.h").read_bytes()),
            "OpenSSL 3 headers required")
    for name in ("libcrypto.lib", "libssl.lib"):
        path = root / "lib" / name
        win.validate(path)
        before = snapshot(path)
        with path.open("rb") as stream:
            require(stream.read(8) == b"!<arch>\n", f"invalid OpenSSL archive: {name}")
            objects = 0
            while stream.tell() < before[2]:
                header = stream.read(60)
                require(len(header) == 60 and header[58:] == b"\x60\n"
                        and header[48:58].strip().isdigit(), "invalid COFF archive member")
                size = int(header[48:58])
                end = stream.tell() + size + size % 2
                require(end <= before[2], "truncated OpenSSL archive")
                member = header[:16].rstrip()
                if member == b"/":
                    require(size <= 64 << 20 and b"__IMPORT_DESCRIPTOR_" not in stream.read(size),
                            f"unexpected OpenSSL import library: {name}")
                elif member != b"//":
                    # A short import has signature 0000 ffff and version 0.
                    # MSVC bigobj uses the same signature with version >= 2.
                    head = stream.read(8)
                    require(size >= 20 and (head[:2] == b"\x64\x86" or
                            (head[:4] == b"\0\0\xff\xff" and head[6:] == b"\x64\x86"
                             and int.from_bytes(head[4:6], "little") >= 2)),
                            f"expected static x64 OpenSSL objects: {name}")
                    objects += 1
                stream.seek(end)
        require(objects and snapshot(path) == before, f"empty or changed OpenSSL archive: {name}")


def verify_reader(reader, pin, pin_sha256, publisher, commit, version, lock_sha256):
    require(checksum(pin_sha256) and reader.name == READER and reader.stat().st_nlink == 1,
            "independent pin digest and a single installed reader image required")
    before = snapshot(reader), snapshot(pin)
    record = document(pin, pin_sha256)
    expected = dict(schema="triai-windows-reader-pin/1", target=TARGET, commit=commit,
                    version=version, lock_sha256=lock_sha256, path=READER, publisher=text(publisher))
    fields(record, [*expected, "sha256", "signature", "chain", "timestamp", "timestamp_chain"])
    require(all(record[k] == v for k, v in expected.items())
            and all(record[k] is True for k in ("signature", "chain", "timestamp_chain")),
            "reader identity or independent trust checks failed")
    stamp = text(record["timestamp"])
    require("T" in stamp and stamp.endswith("Z")
            and datetime.fromisoformat(stamp[:-1] + "+00:00").tzinfo == timezone.utc, "UTC signature timestamp required")
    binary(reader, TARGET)
    require(checksum(record["sha256"]) and digest(reader) == record["sha256"]
            and before == (snapshot(reader), snapshot(pin)), "signed reader differs from approval")
    return record["sha256"]


def environment(win):
    # Keep native toolchain discovery, not ambient signing, Cargo override,
    # Rust compiler wrapper, workspace permissions or reader pin variables.
    names = ("PATH", "TEMP", "TMP", "USERPROFILE", "APPDATA", "LOCALAPPDATA", "PROGRAMDATA",
             "PROGRAMFILES", "PROGRAMFILES(X86)", "PROGRAMW6432", "COMSPEC", "PATHEXT",
             "CARGO_HOME", "RUSTUP_HOME", "INCLUDE", "LIB", "LIBPATH", "VCINSTALLDIR",
             "VSINSTALLDIR", "VCTOOLSINSTALLDIR", "WINDOWSSDKDIR", "WINDOWSSDKVERSION",
             "UNIVERSALCRTSDKDIR", "UCRTVERSION", "VCPKG_INSTALLATION_ROOT")
    env = {name: os.environ[name] for name in names if name in os.environ}
    root = Path(env["VCPKG_INSTALLATION_ROOT"]) / "installed" / OPENSSL_TRIPLET
    static_openssl(win, root)
    env.update(SystemRoot=win.environment["SystemRoot"], OPENSSL_DIR=str(root),
               OPENSSL_ROOT_DIR=str(root),
               CARGO_NET_OFFLINE="true", LBUG_BUILD_FROM_SOURCE="1", CMAKE_TOOLCHAIN_FILE=isolation_toolchain(),
               CARGO_BUILD_JOBS="2")
    return env


def checkout(commit, version, env):
    check_commit(commit)

    def git(*args):
        return subprocess.check_output(["git.exe", "--no-optional-locks", *args], cwd=ROOT,
                                       stdin=subprocess.DEVNULL, env=env, timeout=60)

    require(git("rev-parse", "HEAD").strip() == commit.encode("ascii")
            and not git("status", "--porcelain=v1", "--untracked-files=all", "--ignored"),
            "expected a clean dedicated checkout of the approved commit")
    with (ROOT / "Cargo.toml").open("rb") as stream:
        require(re.fullmatch(r"[0-9]+\.[0-9]+\.[0-9]+", version)
                and tomllib.load(stream)["workspace"]["package"]["version"] == version,
                "workspace version mismatch")
    return digest(ROOT / "Cargo.lock")


def build(reader, pin, pin_sha256, publisher, commit, version, output, review):
    win = Windows()
    with ExitStack() as locks:
        for path, folder in ((reader, False), (pin, False), (review, True), (output.parent, True)):
            win.validate(path)
            require(not path.is_relative_to(ROOT), "keep build inputs and outputs outside checkout")
            for parent in reversed(path.parents):
                if parent != Path(path.anchor):
                    win.hold(locks, parent, True)
            win.hold(locks, path, folder)
        require(output.name == DAEMON and not os.path.lexists(output), "fresh daemon output required")
        env = environment(win)
        lock = checkout(commit, version, env)
        signed = verify_reader(reader, pin, pin_sha256, publisher, commit, version, lock)
        env.update(TRIAI_INSTALLED_READER_SHA256=signed, TRIAI_COMMIT=commit)

        def capture(*args, timeout=120):
            return subprocess.check_output(args, cwd=ROOT, stdin=subprocess.DEVNULL, env=env,
                                           encoding="utf-8", timeout=timeout)

        require(all(env.get(key) for key in ("INCLUDE", "LIB", "VCTOOLSINSTALLDIR", "WINDOWSSDKDIR")),
                "open a native x64 MSVC developer shell")
        require(capture("ninja.exe", "--version", timeout=30).strip(), "Ninja required")
        rustc = capture("rustc.exe", "-vV", timeout=30).strip()
        require("host: " + TARGET in rustc.splitlines(), "native x64 MSVC Rust required")
        options = ["--locked", "--offline", "--target", TARGET, "-p", "triai-daemon",
                   "--no-default-features", "--features", FEATURES]
        with tempfile.TemporaryDirectory(prefix="daemon-", dir=output.parent) as tmp:
            base = Path(tmp)
            target = base / "build"
            env["CARGO_TARGET_DIR"] = str(target)
            check_native_ssl(review, TARGET, Path(env["OPENSSL_DIR"]).resolve(strict=True))
            tree = capture("cargo.exe", "tree", *options, "-e", "features", "-i", "lbug")
            check_source(TARGET, (ROOT / "Cargo.lock").read_text(encoding="utf-8"), tree, env)
            subprocess.run(["cargo.exe", "build", *options, "--release", "--bin", "triai-daemon",
                            "--target-dir", target], cwd=ROOT, env=env, stdin=subprocess.DEVNULL,
                           stdout=sys.stderr, check=True, timeout=7200)
            check_native_ssl(review, TARGET, Path(env["OPENSSL_DIR"]).resolve(strict=True))
            program = target / TARGET / "release" / DAEMON
            check_isolated_archive(program.parent, TARGET)
            win.validate(program)
            # Cargo may hard-link its output into deps/. Publish a separate
            # file via same-volume Windows rename, which refuses replacement.
            candidate = base / DAEMON
            with ExitStack() as compiled:
                for directory in (base, target, target / TARGET, program.parent):
                    win.hold(compiled, directory, True)
                win.hold(compiled, program, False)
                binary(program, TARGET)
                daemon = digest(program)
                with program.open("rb") as src, candidate.open("xb") as dst:
                    shutil.copyfileobj(src, dst)
            require(daemon != signed and digest(candidate) == daemon
                    and checkout(commit, version, env) == lock
                    and verify_reader(reader, pin, pin_sha256, publisher, commit, version, lock) == signed,
                    "build inputs or output changed")
            candidate.rename(output)
            win.hold(locks, output, False)
            require(output.stat().st_nlink == 1 and digest(output) == daemon, "daemon output changed")
        return dict(schema="triai-windows-daemon-build/1", target=TARGET, commit=commit,
                    version=version, lock_sha256=lock, reader_sha256=signed, daemon_sha256=daemon,
                    pin_sha256=pin_sha256, features=FEATURES, rustc=rustc)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("reader", type=Path)
    parser.add_argument("--review", type=Path, required=True)
    parser.add_argument("--pin", type=Path, required=True)
    parser.add_argument("--pin-sha256", required=True)
    parser.add_argument("--publisher", required=True)
    parser.add_argument("--commit", required=True)
    parser.add_argument("--version", required=True)
    parser.add_argument("--output", type=Path, required=True)
    try:
        record = build(**vars(parser.parse_args()))
    except (OSError, ValueError, KeyError, TypeError, RuntimeError, subprocess.SubprocessError) as error:
        parser.exit(1, f"Windows daemon build failed: {error}\n")
    print(json.dumps(record, sort_keys=True, separators=(",", ":")))


if __name__ == "__main__":
    main()
