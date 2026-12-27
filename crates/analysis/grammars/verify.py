"""Offline source intake: read immutable blobs, never execute upstream build scripts."""
import argparse
import hashlib
import json
import re
import subprocess
from pathlib import Path

ROOT = Path(__file__).resolve().parent


def audit(lock, revision, sources, notice):
    if revision != lock["commit"]:
        raise ValueError("revision drift")
    match = re.search(rb"^#define LANGUAGE_VERSION (\d+)$", sources["src/parser.c"], re.M)
    if not match or not 13 <= int(match[1]) <= 15 or int(match[1]) != lock["abi"]:
        raise ValueError("ABI mismatch")
    for filename, digest in lock["sha256"].items():
        if filename not in sources or hashlib.sha256(sources[filename]).hexdigest() != digest:
            raise ValueError(f"missing or changed {filename}")
    if lock["license"] != "MIT" or not notice or sources.get("LICENSE") != notice:
        raise ValueError("missing verified MIT notice")
    if b"pub const LANGUAGE: LanguageFn" not in sources["bindings/rust/lib.rs"]:
        raise ValueError("missing Rust LANGUAGE binding")


def negatives(lock, revision, sources, notice):
    scanner = "scanner.rs" if "scanner.rs" in sources else "src/scanner.c"
    cases = [
        ("wrong revision", sources, notice, "revision drift"),
        (revision, {**sources, scanner: b""}, notice, scanner),
        (revision, {**sources, "src/parser.c": b"#define LANGUAGE_VERSION 16"}, notice, "ABI mismatch"),
        (revision, sources, b"", "MIT notice"),
    ]
    for name in ("common/scanner.h", "LICENSE"):
        if name in sources:
            cases.append((revision, {k: v for k, v in sources.items() if k != name}, notice, name))
    for rev, candidate, license_text, reason in cases:
        try:
            audit(lock, rev, candidate, license_text)
        except ValueError as exc:
            if reason not in str(exc):
                raise
        else:
            raise ValueError(f"unexpected acceptance: {reason}")
    print(f"Rejected {len(cases)} invalid inputs")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("candidate", choices=["arkts/source", "cangjie/source", "cangjie/quarantined"])
    parser.add_argument("bare_repository", type=Path)
    parser.add_argument("--negative-tests", action="store_true")
    args = parser.parse_args()
    path = ROOT / (args.candidate + ".json")
    lock = json.loads(path.read_text(encoding="utf-8"))

    def git(*command):
        return subprocess.check_output(["git", "--no-replace-objects", "-C", str(args.bare_repository), *command])

    revision = git("rev-parse", "--verify", "HEAD^{commit}").decode().strip()
    if revision != lock["commit"]:
        raise ValueError("revision drift")
    sources = {f: git("cat-file", "blob", revision + ":" + f) for f in lock["sha256"]}
    notice = (path.parent / "LICENSE.upstream").read_bytes() if lock["license"] else None
    if args.negative_tests:
        negatives(lock, revision, sources, notice)
    audit(lock, revision, sources, notice)
    print(f"{args.candidate}: {revision} matches source lock and license notice. No ABI execution.")


if __name__ == "__main__":
    try:
        main()
    except (ValueError, OSError, subprocess.CalledProcessError) as error:
        raise SystemExit(f"BLOCKED: {error}") from error
