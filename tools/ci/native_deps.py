"""Verify the pinned lbug crate or a separately downloaded approved diagnostic archive."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import sys

ROOT = Path(__file__).resolve().parents[2]
CONFIG = json.loads((ROOT/"crates/store/native-deps.json").read_bytes())
OVERRIDES = ("LBUG_LIBRARY_DIR","LBUG_INCLUDE_DIR","LBUG_SOURCE_DIR","LBUG_SHARED",
             "LBUG_PRECOMPILED_RUN_ID","LBUG_VERSION","LBUG_GITHUB_REPOSITORY")


def check_source(target, lock, tree, env):
    if target not in CONFIG["targets"]:
        raise ValueError("unknown target")
    if env.get("LBUG_BUILD_FROM_SOURCE") != "1" or any(k in env for k in OVERRIDES):
        raise ValueError("source build has external overrides")
    if any(env.get(k) for k in ("LD_PRELOAD","DYLD_INSERT_LIBRARIES","DYLD_LIBRARY_PATH")):
        raise ValueError("unexpected loader override")
    pinned = CONFIG["lbug"]
    blocks = [s for s in lock.split("[[package]]") if re.search('^name = "lbug"$',s,re.M)]
    if len(blocks) != 1 or any(f'{k} = "{pinned[k]}"' not in blocks[0].splitlines()
                               for k in ("version","checksum")):
        raise ValueError("lbug lock drift")
    if f'lbug v{pinned["version"]}' not in tree or 'lbug feature "arrow"' in tree:
        raise ValueError("unexpected lbug version or Arrow activation")
    return CONFIG["targets"][target]


def isolation_toolchain():
    return (ROOT / "tools/ci/lbug/toolchain.cmake").resolve(strict=True).as_posix()


def mac_static_ssl(prefix, destination):
    """Expose only static OpenSSL 3 archives to CMake and the Rust linker."""
    import shutil
    prefix = Path(prefix).resolve(strict=True)
    destination = Path(destination)
    header = (prefix / "include/openssl/opensslv.h").read_text(encoding="utf-8")
    if not re.search(r"(?m)^#\s*define\s+OPENSSL_VERSION_MAJOR\s+3\s*$", header):
        raise ValueError("expected OpenSSL 3 headers")
    if not destination.is_absolute() or any(c in str(destination) for c in "\n\r"):
        raise ValueError("expected an absolute staging path")
    destination.mkdir(mode=0o700)
    (destination / "include").mkdir()
    (destination / "include/openssl").symlink_to(prefix / "include/openssl", target_is_directory=True)
    (destination / "lib").mkdir()
    for name in ("libssl.a", "libcrypto.a"):
        archive = prefix / "lib" / name
        with archive.open("rb") as source:
            if source.read(8) != b"!<arch>\n":
                raise ValueError("expected native static archive: " + name)
        shutil.copyfile(archive, destination / "lib" / name)
    return str(destination)


def check_isolated_archive(profile, target):
    """A fresh, explicit Cargo target directory contains one static engine."""
    from lbug_archive import verify
    name = "lbug.lib" if target.endswith("windows-msvc") else "liblbug.a"
    candidates = list(Path(profile).glob("build/lbug-*/out/build/src/" + name))
    if len(candidates) != 1:
        raise ValueError("expected one isolated LadybugDB archive")
    return verify(candidates[0], target)


def check_external(target, path):
    record = CONFIG["external"].get(target)
    if not record or path.is_symlink() or not path.is_file():
        raise ValueError("unapproved archive or target")
    sha = hashlib.sha256()
    with path.open("rb") as stream:
        for part in iter(lambda: stream.read(1024*1024), b""):
            sha.update(part)
    if sha.hexdigest() != record["sha256"]:
        raise ValueError("archive digest mismatch")
    return record


if __name__=="__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("target",choices=CONFIG["targets"])
    group = parser.add_mutually_exclusive_group(required=True)
    group.add_argument("--archive", type=Path)
    group.add_argument("--tree", type=Path)
    args = parser.parse_args()
    if sys.version_info[:2] < (3,9):
        parser.error("Python 3.9+ required")
    result = check_external(args.target,args.archive) if args.archive else check_source(
        args.target,(ROOT/"Cargo.lock").read_text(encoding="utf-8"),
        args.tree.read_text(encoding="utf-8"),os.environ)
    print(json.dumps(result,sort_keys=True))
