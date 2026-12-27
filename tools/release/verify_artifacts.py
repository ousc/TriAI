"""Check an offline triAI installer inventory. Never authorizes release."""
import argparse
import hashlib
import json
from pathlib import Path
import re
import stat
import sys
import unicodedata

EXPECTED = {
    ("aarch64-apple-darwin", ".dmg"),
    ("x86_64-apple-darwin", ".dmg"),
    ("x86_64-pc-windows-msvc", ".exe"),
    ("x86_64-unknown-linux-gnu", ".deb"),
    ("x86_64-unknown-linux-gnu", ".AppImage"),
}
FIELDS = {"name", "target", "version", "commit", "size", "sha256"}


def unique_object(pairs):
    result = {}
    for key, value in pairs:
        if key in result:
            raise ValueError(f"duplicate JSON key: {key!r}")
        result[key] = value
    return result


def digest(path):
    h = hashlib.sha256()
    with path.open("rb") as stream:
        for chunk in iter(lambda: stream.read(1024 * 1024), b""):
            h.update(chunk)
    return h.hexdigest()


def check_commit(commit):
    if (not isinstance(commit, str) or len(commit) not in (40, 64)
            or not re.fullmatch(r"[0-9a-f]+", commit) or not commit.strip("0")):
        raise ValueError("expected a full 40- or 64-digit Git commit ID")


def validate_rows(rows, commit, version):
    """Apply the same rules before artifact download and after extraction."""
    check_commit(commit)
    if not isinstance(version,str) or not re.fullmatch(
            r"[0-9]+(?:\.[0-9]+){2}(?:-[\w.-]+)?(?:\+[\w.-]+)?", version, re.ASCII):
        raise ValueError("expected a version without tag prefix")
    if not isinstance(rows, list) or len(rows) != len(EXPECTED):
        raise ValueError("expected five entries")
    remaining = EXPECTED.copy()
    seen = set()
    for row in rows:
        if not isinstance(row, dict) or set(row) != FIELDS:
            raise ValueError("incorrect artifact fields")
        if any(not isinstance(row[k], str) for k in FIELDS - {"size"}):
            raise ValueError("expected string metadata")
        name = row["name"]
        normalized = unicodedata.normalize("NFC",name).casefold()
        if (normalized in seen or re.search(r'[/\\:*?"<>|\x00-\x1f]',name) or
                normalized.startswith(("triai-host-internal-", ".", " "))):
            raise ValueError(f"unknown, duplicate or unsafe filename: {name!r}")
        seen.add(normalized)
        key = row["target"], Path(name).suffix
        if key not in remaining:
            raise ValueError(f"unexpected or repeated target and format: {key!r}")
        remaining.remove(key)
        if row["commit"] != commit or row["version"] != version:
            raise ValueError(f"commit or version mismatch: {name!r}")
        if type(row["size"]) is not int or row["size"] <= 0:
            raise ValueError(f"invalid size: {name!r}")
        if not re.fullmatch("[a-f0-9]{64}",row["sha256"]):
            raise ValueError(f"invalid SHA-256: {name!r}")


def snapshot(path, *, folder=False):
    try:
        info = path.lstat()
    except FileNotFoundError as error:
        raise ValueError(f"missing inventory entry: {path.name!r}") from error
    kind = stat.S_ISDIR if folder else stat.S_ISREG
    if not kind(info.st_mode) or getattr(info,"st_file_attributes",0) & getattr(stat,"FILE_ATTRIBUTE_REPARSE_POINT",0x400):
        raise ValueError(f"expected regular file or unredirected directory: {path.name!r}")
    return (info.st_dev,info.st_ino,info.st_size,info.st_mtime_ns,info.st_ctime_ns)


def verify(manifest, directory, commit, version):
    before = snapshot(manifest)
    if before[2] > 65536:
        raise ValueError("expected a regular manifest of at most 64 KiB")
    rows = json.loads(manifest.read_text(encoding="utf-8"), object_pairs_hook=unique_object)
    validate_rows(rows,commit,version)
    parent = snapshot(directory,folder=True)
    names = {p.name for p in directory.iterdir()}
    if names != {row["name"] for row in rows}:
        raise ValueError("expected exactly the five listed installer files")
    files = {name:snapshot(directory/name) for name in names}
    identities = [item[:2] for item in files.values() if item[1]]
    if len(set(identities)) != len(identities):
        raise ValueError("multiple installer names refer to the same file")
    for row in rows:
        name = row["name"]
        path = directory/name
        if files[name][2] != row["size"]:
            raise ValueError(f"invalid size: {name!r}")
        if digest(path) != row["sha256"]:
            raise ValueError(f"SHA-256 mismatch: {name!r}")
    if (snapshot(manifest) != before or snapshot(directory,folder=True) != parent or
            {p.name:snapshot(p) for p in directory.iterdir()} != files):
        raise ValueError("inventory changed during verification")
    return rows


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("manifest", type=Path)
    parser.add_argument("directory", type=Path)
    parser.add_argument("--commit", required=True)
    parser.add_argument("--version", required=True)
    parser.add_argument("--builds", type=Path, help="independent records from the expected workflow run")
    parser.add_argument("--stage", choices=("internal", "final"))
    parser.add_argument("--run-id", type=int)
    parser.add_argument("--attempt", type=int)
    parser.add_argument("--require-signatures", action="store_true",
                        help="always fail until platform verification is available")
    args = parser.parse_args(argv)
    try:
        fields = (args.builds, args.stage, args.run_id, args.attempt)
        if any(value is not None for value in fields):
            if None in fields:
                raise ValueError("supply builds, stage, run-id and attempt together")
            from build_identity import verify_bound
            verify_bound(args.manifest,args.directory,args.builds,args.stage,args.commit,
                         args.version,args.run_id,args.attempt)
            print(f"Build identity matches: {args.stage} run {args.run_id}, attempt {args.attempt}.")
        else:
            verify(args.manifest, args.directory, args.commit, args.version)
    except (OSError, ValueError, RecursionError) as error:
        print(f"Inventory failed: {error}", file=sys.stderr)
        return 1
    print("Inventory matches: 5 files, 4 targets. Signatures NOT verified. Internal testing only.")
    if args.require_signatures:
        print("Release blocked: platform verification unavailable.", file=sys.stderr)
        return 3
    return 0


if __name__ == "__main__":
    sys.exit(main())
