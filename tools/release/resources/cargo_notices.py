"""Read locked Cargo archives offline. Reports source material, never distribution rights."""
import argparse
from collections import Counter
import hashlib
import json
import os
from pathlib import Path
import re
import sys
import tarfile

from inventory import LOCKS, ROOT, nested_license, snapshot, tomllib
from verify_artifacts import unique_object

REGISTRY = "registry+https://github.com/rust-lang/crates.io-index"
LOCKFILES = tuple(ROOT / path for path in LOCKS if path.endswith("Cargo.lock"))
NOTICE = re.compile(r"(?:licen[cs]es?|unlicense|notices?|copying|copyright|patents)"
                    r"(?:[-_. ][a-z0-9_.+ -]+)?", re.I)
MAX_TEXT = 8 * 1024 * 1024
MAX_CRATE_TEXT = 32 * 1024 * 1024

# Only the leading declaration goes into the notice bundle. Each range is
# bound to an inspected archive, including its exact line endings.
SOURCE_HEADERS = {
    ("cesu8", "1.1.0", "6d43a04d8753f35258c91f8ec639f792891f748a1edbd759cf1dcea3382ad83c"): 8,
    ("datafusion-physical-expr-adapter", "50.3.0", "815acced725d30601b397e39958e0e55630e0a10d66ef7769c14ae6597298bb0"): 16,
    ("datafusion-pruning", "50.3.0", "cd1e59e2ca14fe3c30f141600b10ad8815e2856caa59ebbd0e3e07cd3d127a65"): 16,
    ("unic-char-property", "0.9.0", "a8c57a407d9b6fa02b4795eb81c5b6652060a15a7903ea981f3d723e6c0be221"): 9,
    ("unic-char-range", "0.9.0", "0398022d5f700414f6b899e10b8348231abf9173fa93144cbc1a43b9793c1fbc"): 9,
    ("unic-common", "0.9.0", "80d7ff825a6a654ee85a63e80f92f054f904f21e7d12da4e22f9834a4aaa35bc"): 9,
    ("unic-ucd-ident", "0.9.0", "e230a37c0381caa9219d67cf063aa3a375ffed5bf541a452db16e744bdab6987"): 9,
    ("unic-ucd-version", "0.9.0", "96bd2f2237fe450fcd0a1d2f5f4e91711124f7857ba2e964247776ebeeb7b0c4"): 9,
    ("winapi-i686-pc-windows-gnu", "0.4.0", "ac3b87c63620426dd9b991e5ce0329eff545bccbbb34f3be09ff6fb6ab51b7b6"): 6,
    ("winapi-x86_64-pc-windows-gnu", "0.4.0", "712e227841d057c1ee1cd2fb22fa7e5a5461ae8e48fa2ca79ec42cfc1931183f"): 6,
}

# The root Cargo.lock pins both crates.io archives. Each contains licensing
# terms in AUTHORS. Never classify arbitrary author lists as license files.
REVIEW_MEMBERS = {
    **dict.fromkeys(SOURCE_HEADERS, "src/lib.rs"),
    ("r-efi", "5.3.0", "69cdb34c158ceb288df11e18b4bd39de994f6657d83847bdffdbd7f346754b0f"): "AUTHORS",
    ("r-efi", "7.2.0", "985ede7b27e96936c369ba18787c9178af0ef38d130792fc88e936242a7071c4"): "AUTHORS",
    # apps/desktop/src-tauri/Cargo.lock. The MPL declaration is a reference
    # only. Retain its exact three lines, never the remainder of the source.
    ("selectors", "0.36.1", "c5d9c0c92a92d33f08817311cf3f2c29a3538a8240e94a6a3c622ce652d7e00c"): "lib.rs",
}


def locks(paths):
    documents = {}
    packages = {}
    for path in paths:
        path = path.absolute()
        label = path.relative_to(ROOT).as_posix() if path.is_relative_to(ROOT) else str(path)
        before = snapshot(path)
        raw = path.read_bytes()
        if before != snapshot(path):
            raise ValueError("lock changed: " + label)
        docs = tomllib.loads(raw.decode("utf-8"))["package"]
        documents[label] = {"sha256": hashlib.sha256(raw).hexdigest(), "packages": len(docs)}
        for entry in docs:
            name, version = entry["name"], entry["version"]
            if not (re.fullmatch(r"[a-zA-Z0-9_-]+", name) and re.fullmatch(r"[a-zA-Z0-9.+_-]+", version)):
                raise ValueError("invalid locked package in " + label)
            key = (name, version, entry.get("source", ""), entry.get("checksum", ""))
            packages.setdefault(key, set()).add(label)
    return documents, packages


def caches(homes):
    archives = {}
    for home in homes:
        root = home / "registry/cache"
        if not root.exists():
            continue
        snapshot(root, folder=True)
        for subdir in sorted(root.iterdir()):
            # Cargo source replacements can use a different cache directory.
            # Always trust the crates.io lock checksum, not the directory name.
            if subdir.is_symlink():
                # A registry alias must not redirect the scan outside its cache.
                # Unavailable archives remain visible as gaps in the report.
                print("Skipping linked registry:", subdir.name, file=sys.stderr)
                continue
            if subdir.is_dir() and re.fullmatch(r".+-[0-9a-f]+", subdir.name):
                snapshot(subdir, folder=True)
                for path in subdir.glob("*.crate"):
                    archives.setdefault(path.name, set()).add(path.absolute())
    return archives


def member_text(bundle, member):
    if not member.isfile() or not 0 <= member.size <= MAX_TEXT:
        raise ValueError("invalid text member " + member.name)
    with bundle.extractfile(member) as stream:
        data = stream.read(MAX_TEXT + 1)
    if len(data) != member.size:
        raise ValueError("truncated text member " + member.name)
    return data


def vcs_location(bundle, member):
    """An optional source locator only. It never fills a missing license."""
    if not member.isfile() or not 0 < member.size <= 65536:
        return None, None
    try:
        record = json.loads(member_text(bundle, member).decode("utf-8"), object_pairs_hook=unique_object)
    except (ValueError, RecursionError):
        return None, None
    if not isinstance(record, dict) or set(record) != {"git", "path_in_vcs"}:
        return None, None
    git, path = record["git"], record["path_in_vcs"]
    if (not isinstance(git, dict) or set(git) - {"sha1", "dirty"}
            or git.get("dirty", False) is not False):
        return None, None
    sha = git.get("sha1")
    if not isinstance(sha, str) or not re.fullmatch("[0-9a-f]{40}", sha) or not sha.strip("0"):
        return None, None
    # Cargo represents the repository root by the empty string. Never infer
    # this location from absent metadata or accept traversal or URL fragments.
    if not isinstance(path, str) or (path and any(
            part in (".", "..") or not re.fullmatch(r"[a-zA-Z0-9_.+-]+", part)
            for part in path.split("/"))):
        return None, None
    return sha, path


def inspect_archive(stream, name, version, checksum):
    """Only read regular members. Never unpack or evaluate package scripts."""
    prefix = name + "-" + version + "/"
    contents = {}
    manifest = None
    location = None
    supplement = REVIEW_MEMBERS.get((name, version, checksum))
    # Only retain Git object identifiers, never source bytes in the notices.
    source_blobs = {}
    remaining = MAX_CRATE_TEXT
    with tarfile.open(fileobj=stream, mode="r|gz") as bundle:
        for member in bundle:
            if member.isdir():
                continue
            relative = member.name.removeprefix(prefix)
            parts = relative.split("/")
            if relative == member.name or any(p in ("", ".", "..") or "\\" in p
                                              or not p.isprintable() for p in parts):
                raise ValueError("unexpected Cargo archive path")
            if relative == "Cargo.toml":
                if manifest is not None:
                    raise ValueError("duplicate Cargo.toml")
                manifest = tomllib.loads(member_text(bundle, member).decode("utf-8"))["package"]
                continue
            if relative == ".cargo_vcs_info.json":
                location = vcs_location(bundle, member) if location is None else (None, None)
                continue
            if ((name in {"deepsize_derive", "lance-namespace-reqwest-client"}
                    and relative in {"Cargo.toml.orig", "src/lib.rs"})
                    or (name == "random_word" and relative == "src/br/en.br")):
                if relative in source_blobs:
                    raise ValueError("duplicate provenance member")
                raw = member_text(bundle, member)
                source_blobs[relative] = hashlib.sha1(
                    b"blob %d\0" % len(raw) + raw, usedforsecurity=False).hexdigest()
                continue
            if relative != supplement and not nested_license(relative) and (
                    not NOTICE.fullmatch(parts[-1]) or parts[-1].lower().endswith(
                        (".rs", ".c", ".cpp", ".h", ".py", ".js", ".ts", ".go"))):
                continue
            if relative in contents or member.size > remaining:
                raise ValueError("duplicate or oversized license material")
            contents[relative] = member_text(bundle, member)
            remaining -= member.size
    if not manifest or manifest.get("name") != name or manifest.get("version") != version:
        raise ValueError("Cargo identity mismatch")
    if supplement == "AUTHORS":
        material = contents.get(supplement, b"")
        if not material.startswith(b"LICENSE:") or not all(
                label in material for label in (b"AUTHORS-MIT:", b"AUTHORS-ASL:", b"AUTHORS-LGPL:")):
            raise ValueError("missing pinned AUTHORS license statements")
    elif supplement == "src/lib.rs":
        count = SOURCE_HEADERS[name, version, checksum]
        lines = contents.get(supplement, b"").splitlines()
        if (len(lines) < count or any(not line.startswith(b"//") for line in lines[:count])
                or b"Apache License" not in b"\n".join(lines[:count])):
            raise ValueError("missing pinned source declaration")
    elif supplement == "lib.rs":
        header = b"".join(contents.get(supplement, b"").splitlines(keepends=True)[:3])
        if (len(header) > 1024 or b"Mozilla Public" not in header
                or b"mozilla.org/MPL/2.0/" not in header):
            raise ValueError("missing pinned selectors MPL declaration")
    declared = manifest.get("license-file")
    if declared:
        declared = declared.removeprefix("./")
        if any(p in ("", ".", "..") or "\\" in p or not p.isprintable() for p in declared.split("/")):
            raise ValueError("unsafe license-file in Cargo.toml")
        if declared not in contents and declared not in ("Cargo.toml", ".cargo_vcs_info.json"):
            # Arbitrary license-file names may precede Cargo.toml in the archive.
            stream.seek(0)
            with tarfile.open(fileobj=stream, mode="r|gz") as bundle:
                for member in bundle:
                    if member.name == prefix + declared:
                        if declared in contents or member.size > remaining:
                            raise ValueError("duplicate or oversized license-file")
                        contents[declared] = member_text(bundle, member)
    return manifest, declared, contents, location or (None, None), source_blobs


def collect_copy(path, key, read):
    name, version, _, expected = key
    before = snapshot(path)
    with path.open("rb") as stream:
        hash_value = hashlib.sha256()
        for chunk in iter(lambda: stream.read(1024 * 1024), b""):
            hash_value.update(chunk)
        if hash_value.hexdigest() != expected:
            raise ValueError("checksum mismatch")
        stream.seek(0)
        results = inspect_archive(stream, name, version, expected) if read else None
    if before != snapshot(path):
        raise ValueError("cache changed during inspection")
    return results


def examine(key, paths, row, texts, notice=None):
    name, version, _, checksum = key
    row["copies"] = len(paths)
    row["source_url"] = f"https://crates.io/api/v1/crates/{name}/{version}/download"
    if not re.fullmatch("[0-9a-f]{64}", checksum):
        row["errors"].append("missing or invalid locked checksum")
        return
    if not paths:
        row["gaps"].append("absent_archive")
        return
    verified = None
    for path in sorted(paths):
        try:
            result = collect_copy(path, key, verified is None)
            if result is not None:
                verified = result
        except (ValueError, KeyError, TypeError, AttributeError, EOFError, OSError, tarfile.TarError) as exc:
            row["errors"].append(f"{path}: {exc}")
    # A conflicting cache must not silently borrow a correct copy's status.
    if row["errors"]:
        return
    package, declared, files, (sha, path_in_vcs), source_blobs = verified
    if source_blobs:
        row["source_blobs"] = source_blobs
    row.update(repository=package.get("repository"), declared_license=package.get("license"),
               license_file=declared, notices={}, git_sha1=sha, path_in_vcs=path_in_vcs)
    if declared and declared not in files:
        row["gaps"].append("declared_file_missing")
    if not package.get("license") and not declared:
        row["gaps"].append("undeclared_license")
    root_license = False
    for path, raw in sorted(files.items()):
        supplemental = path == REVIEW_MEMBERS.get((name, version, checksum))
        if supplemental:
            row["archive_review"] = dict(member=path, member_sha256=hashlib.sha256(raw).hexdigest(),
                                         archive_sha256=checksum, status="pending")
            if path in ("lib.rs", "src/lib.rs"):
                count = 3 if path == "lib.rs" else SOURCE_HEADERS[name, version, checksum]
                raw = b"".join(raw.splitlines(keepends=True)[:count])
                path += f"#L1-L{count}"
                row["archive_review"].update(lines=[1, count], declaration_only=True)
        digest = hashlib.sha256(raw).hexdigest()
        row["notices"][path] = digest
        try:
            valid = raw.decode("utf-8-sig").strip() and b"\0" not in raw
        except UnicodeDecodeError:
            valid = False
        if not valid:
            row["gaps"].append("unreadable_notice")
            continue
        if supplemental:
            row["archive_review"].update(notice=path, sha256=digest)
        elif path == declared or ("/" not in path and path.lower().startswith(("licen", "copying", "unlicense"))):
            root_license = True
        if notice is not None:
            notice(row, path, raw)
        if texts is not None:
            texts.write(f"{name}-{version}/{path}  sha256:{digest}\n\n".encode("utf-8"))
            texts.write(raw + b"\n\n")
    if not root_license:
        row["gaps"].append("missing_root_license")


def scan(homes, extra_locks, texts=None, notice=None):
    documents, packages = locks([*LOCKFILES, *extra_locks])
    archives = caches(homes)
    rows = []
    counts = Counter(local_packages=0, crates_io=0, verified_archives=0, with_errors=0, with_gaps=0)
    gap_counts = Counter()
    for key, labels in sorted(packages.items()):
        name, version, source, checksum = key
        row = dict(name=name, version=version, source=source or None, checksum=checksum or None,
                   locks=sorted(labels), gaps=[], errors=[], git_sha1=None, path_in_vcs=None)
        if not source:
            counts["local_packages"] += 1
        elif source != REGISTRY:
            row["gaps"].append("external_non_crates_io")
        else:
            counts["crates_io"] += 1
            examine(key, archives.get(f"{name}-{version}.crate", ()), row, texts, notice)
            if not row["errors"] and "absent_archive" not in row["gaps"]:
                counts["verified_archives"] += 1
        row["gaps"] = sorted(set(row["gaps"]))
        gap_counts.update(row["gaps"])
        counts["with_gaps"] += int(bool(row["gaps"]))
        counts["with_errors"] += int(bool(row["errors"]))
        rows.append(row)
    return dict(schema="triai-cargo-notices/1", locks=documents, packages=rows,
                summary=dict(total=len(rows), gaps=dict(gap_counts), **counts))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--cargo-home", action="append", type=Path,
                        help="repeat to combine local Cargo caches")
    parser.add_argument("--extra-lock", action="append", type=Path, default=[])
    parser.add_argument("--strict", action="store_true", help="fail on incomplete coverage")
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--summary", action="store_true")
    mode.add_argument("--texts", action="store_true", help="write verified source notices only")
    args = parser.parse_args()
    homes = args.cargo_home or [Path(os.environ.get("CARGO_HOME", Path.home() / ".cargo"))]
    report = scan(homes, args.extra_lock, sys.stdout.buffer if args.texts else None)
    summary = report["summary"]
    if args.summary or args.texts:
        print(json.dumps(summary, sort_keys=True), file=sys.stderr if args.texts else sys.stdout)
    else:
        print(json.dumps(report, sort_keys=True, indent=2))
    return 2 if summary["with_errors"] else int(args.strict and summary["with_gaps"] > 0)


if __name__ == "__main__":
    sys.exit(main())
