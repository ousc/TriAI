"""Compare frontend_notices.cjs output with a local npm tarball cache, offline."""
import argparse
import base64
import gzip
import hashlib
import io
import json
import os
from pathlib import Path
import re
import stat
import tarfile
import zlib

from inventory import ROOT, encode, require, snapshot
from verify_artifacts import unique_object

MIB = 1024 * 1024
LICENSE = re.compile(r"(?:licen[sc]es?|copying)(?:[ ._-].+)?", re.I)
NOTICE = re.compile(r"(?:notices?|copyright|third[ _-]?party(?:[ _-]?(?:notices?|licen[sc]es?)"
                    r"(?:text)?)?)(?:[ ._-].+)?", re.I)
KEY = re.compile(r"  /((?:@[a-z0-9][a-z0-9.-]*/)?[a-z0-9][a-z0-9.-]*)@"
                 r"(\d+\.\d+\.\d+)((?:\([a-zA-Z0-9@./_-]+\))*):")
SRI = re.compile(r"    resolution: \{integrity: (sha512-[A-Za-z0-9+/]{86}==)\}")
OXIDE = "@tailwindcss/oxide-wasm32-wasi@4.3.5"
OXIDE_SRI = ("sha512-OJhFmlEfdzMr+avACdi40RPtnkW0B6hXyxL/8r+tnEHBWZji36CYRjEXrrvgBmaY"
             "sD3oEOBqwYFRKsYvzFe7Bw==")
WASM_UTIL = "@tybys/wasm-util"
WASM_PATH = "node_modules/" + WASM_UTIL
WASM_MANIFEST = "25f12211a053d9b47c9c4604191a8367317898a25445c8455f329a90741c5b61"
WASM_LICENSE = re.compile(rb'"license"[ \t\r\n]*:[ \t\r\n]*"MIT"')


def sha(data):
    return hashlib.sha256(data).hexdigest()


def declaration_review(row, child, raw):
    """Retain just the original license field, never authors or install scripts."""
    require(row["key"] == OXIDE and row["integrity"] == OXIDE_SRI
            and WASM_UTIL in row.get("locked_bundles", [])
            and child["name"] == WASM_UTIL and child["path"] == WASM_PATH
            and child.get("version") == "0.10.3" and "missing_root_license" in child["gaps"]
            and child.get("manifest_sha256") == WASM_MANIFEST and child.get("declared_license") == "MIT"
            and isinstance(raw, str) and raw.isascii() and len(raw) <= 128
            and WASM_LICENSE.fullmatch(raw.encode("ascii")),
            "unexpected bundled declaration")
    return dict(status="pending", declaration_only=True,
                parent=OXIDE, integrity=OXIDE_SRI, member=WASM_PATH + "/package.json",
                name=WASM_UTIL, version=child["version"], manifest_sha256=child["manifest_sha256"],
                declaration=raw, sha256=sha(raw.encode("utf-8")))


def read(path, limit):
    before = snapshot(path)
    require(before[2] <= limit, "oversize file: " + path.name)
    flags = os.O_RDONLY | getattr(os, "O_NOFOLLOW", 0) | getattr(os, "O_NONBLOCK", 0)
    with os.fdopen(os.open(path, flags | getattr(os, "O_BINARY", 0)), "rb") as f:
        info = os.fstat(f.fileno())
        require(stat.S_ISREG(info.st_mode) and (info.st_dev, info.st_ino) == before[:2],
                "changed file: " + path.name)
        data = f.read(before[2] + 1)
        require(len(data) == before[2] and snapshot(path) == before, "changed file: " + path.name)
    return data


def check_lock(report, *, audited=False):
    # A digest copied into a report cannot authenticate its individual SRI fields.
    lock = read(ROOT / "pnpm-lock.yaml", 8 * MIB)
    lines = lock.decode("utf-8-sig").splitlines()
    require(sha(lock) == report["lock_sha256"] and lines[0] == "lockfileVersion: '6.0'",
            "wrong pnpm lock")
    pins = {}
    row = None
    bundles = {}
    collecting = False
    for line in lines[lines.index("packages:") + 1:]:
        if not line.strip():
            continue
        if collecting and line.startswith("      "):
            part = re.fullmatch(r"      - (['\"]?)((?:@[a-z0-9.-]+/)?[a-z0-9._-]+)\1", line)
            require(part and part[2] not in bundles[key], "invalid bundled dependency")
            bundles[key].append(part[2])
            continue
        collecting = False
        match = KEY.fullmatch(line)
        if match:
            name, version, peers = match.groups()
            key = name + "@" + version + peers
            require(key not in pins, "duplicate lock entry")
            row = pins[key] = dict(key=key, name=name, version=version, optional=False,
                                   source="npm:" + name + "@" + version)
        else:
            require(row and line.startswith("    "), "unsupported lock entry")
            if line.startswith("    resolution:"):
                match = SRI.fullmatch(line)
                require(match and "integrity" not in row, "unsupported resolution")
                row["integrity"] = match[1]
            elif line == "    optional: true":
                row["optional"] = True
            elif line.startswith(("    bundledDependencies:", "    bundleDependencies:")):
                require(line.endswith(":") and key not in bundles, "unsupported bundled dependencies")
                bundles[key] = []
                collecting = True
    packages = report["packages"]
    require(pins and isinstance(packages, list) and len(packages) == len(pins), "wrong package set")
    for expected, actual in zip(pins.values(), packages):
        require("integrity" in expected and type(actual["installed"]) is bool
                and type(actual["optional"]) is bool and isinstance(actual["notices"], list)
                and all(actual[k] == v for k, v in expected.items()), "package differs from lock")
        locked = bundles.get(expected["key"], [])
        if audited:
            require(actual.get("locked_bundles", []) == locked, "changed embedded npm dependency list")
            pinned = actual["key"] == OXIDE and actual["integrity"] == OXIDE_SRI
            children = actual.get("archive_bundles", [])
            if pinned:
                require(sum(child["path"] == WASM_PATH for child in children) == 1,
                        "missing or duplicate locked wasm-util")
            for child in children:
                if "archive_review" in child or (pinned and child["path"] == WASM_PATH):
                    item = child.get("archive_review")
                    require(isinstance(item, dict) and item.get("declaration_only") is True
                            and item == declaration_review(actual, child, item.get("declaration")),
                            "changed bundled declaration")
        else:
            actual.pop("archive_bundles", None)
            actual.pop("locked_bundles", None)
            actual.pop("upstream_review", None)
            if locked:
                actual["locked_bundles"] = locked


def summary(rows, gaps):
    return dict(locked=len(rows), installed=sum(p["installed"] for p in rows),
                with_notices=sum(bool(p["notices"]) for p in rows),
                texts=sum(len(p["notices"]) for p in rows), gaps=len(gaps))


def safe_parts(path):
    parts = path.split("/")
    require(len(parts) <= 26 and len(path.encode()) <= 4096
            and all(p not in ("", ".", "..") and not re.search(r"[\\:\x00-\x1f\x7f]", p)
                    for p in parts), "unsafe member")
    return parts


def header(row, path):
    return (row["key"] + " / " + path + "\n\n").encode()


def frontend_title(record):
    # The existing approval pins third-party.txt. Include the digest of the
    # archive report in that same approved file, alongside the original texts.
    return "Frontend SHA-256 " + sha(record)


def check_inclusion(review, dependencies):
    from npm_upstream import verify_inclusion
    record = read(review / "frontend.json", 64 * MIB)
    report = json.loads(record, object_pairs_hook=unique_object)
    require(report["schema"] == "triai-frontend-notices/1"
            and report["archive_integrity_checked"] is True, "missing verified npm inventory")
    check_lock(report, audited=True)
    marker = frontend_title(record).encode() + b"\n\n"
    require(dependencies.count(marker) == 1, "frontend inventory not bound to reviewed notices")
    start = offset = dependencies.index(marker) + len(marker)
    for row in report["packages"]:
        verify_inclusion(review, row, dependencies)
        listed = set()
        for item in row["notices"]:
            path, size = item["path"], item["bytes"]
            safe_parts(path)
            title = header(row, path)
            require(path not in listed and type(size) is int and 0 < size <= 8 * MIB
                    and dependencies.startswith(title, offset), "missing npm notice: " + path)
            listed.add(path)
            offset += len(title)
            end = offset + size
            require(sha(dependencies[offset:end]) == item["sha256"]
                    and dependencies.startswith(b"\n\n", end), "changed npm notice: " + path)
            offset = end + 2
        expected = {"node_modules/" + name for name in row.get("locked_bundles", [])}
        actual, nested = set(), set()
        for package in row.get("archive_bundles", []):
            prefix = package["path"]
            require(prefix not in actual and isinstance(package["notices"], list),
                    "duplicate or incomplete bundled package")
            actual.add(prefix)
            for path in package["notices"]:
                require(path.startswith(prefix + "/") and path not in nested, "wrong npm notice owner")
                nested.add(path)
        require(expected <= actual and nested == {p for p in listed if "node_modules" in p.split("/")[:-1]},
                "bundled npm inventory incomplete: " + row["key"])
    require(offset > start and sha(dependencies[start:offset]) == report["notices_sha256"],
            "frontend notices differ from verified inventory")


def inputs(folder):
    report = json.loads(read(folder / "frontend.json", 64 * MIB), object_pairs_hook=unique_object)
    require(report["schema"] == "triai-frontend-notices/1" and report["archive_integrity_checked"] is False
            and isinstance(report["gaps"], list), "expected original frontend inventory")
    check_lock(report)
    text = read(folder / "frontend.txt", 128 * MIB)
    require(sha(text) == report["notices_sha256"]
            and report["summary"] == summary(report["packages"], report["gaps"]), "inventory mismatch")
    records = {}
    offset = 0
    for row in report["packages"]:
        files = records[row["key"]] = {}
        require(row["installed"] or not row["notices"], "unexpected installed notices")
        for item in row["notices"]:
            path, size = item["path"], item["bytes"]
            safe_parts(path)
            prefix = header(row, path)
            require(path not in files and type(size) is int and 0 < size <= 8 * MIB
                    and text.startswith(prefix, offset), "invalid notice header")
            offset += len(prefix)
            data = text[offset:offset + size]
            offset += size
            require(sha(data) == item["sha256"] and text.startswith(b"\n\n", offset)
                    and b"\0" not in data and data.decode("utf-8-sig").strip(), "invalid notice body")
            files[path] = data
            offset += 2
    require(offset == len(text), "unexpected trailing notices")
    return report, records


def members(blob, name, nested, version=None):
    # Bound gzip expansion before parsing even extended tar headers. No member
    # is ever materialized on the filesystem or executed.
    with gzip.GzipFile(fileobj=io.BytesIO(blob), mode="rb") as compressed:
        raw = compressed.read(256 * MIB + 1)
    require(len(raw) <= 256 * MIB and len(raw) % 512 == 0, "invalid tar length")
    records, seen = {}, set()
    roots = {"package"}
    if name.startswith("@types/"):
        short = name.split("/", 1)[1]
        roots.add(short)
        # DefinitelyTyped publishes prior API lines under e.g. "node v24.19".
        if version and re.fullmatch(r"[0-9]+[.][0-9]+[.][0-9]+", version):
            roots.add(short + " v" + version.rsplit(".", 1)[0])
    root = None
    remaining = 32 * MIB
    with tarfile.open(fileobj=io.BytesIO(raw), mode="r:", errors="strict") as source:
        for entry in source:
            # Some npm tarballs repeat dist entries under package/./dist.
            # Normalize only interior dots and reject duplicate notice paths.
            parts = safe_parts(entry.name.replace("/./", "/"))
            if root is None:
                root = parts[0]
            require(root in roots and parts[0] == root and entry.name not in seen and len(seen) < 100000
                    and not entry.linkname and not entry.issparse(), "unexpected tar member")
            seen.add(entry.name)
            if entry.isdir():
                require(entry.size == 0, "invalid directory")
                continue
            require(len(parts) > 1 and entry.type in (tarfile.REGTYPE, tarfile.AREGTYPE)
                    and entry.size >= 0 and entry.offset_data + entry.size <= len(raw), "invalid file")
            relative = parts[1:]
            dest = records
            if "node_modules" in relative[:-1]:
                # Group by the innermost dependency, retaining the full path
                # so multiple versions of the same package remain distinct.
                start = len(relative) - 1 - relative[:-1][::-1].index("node_modules")
                if relative[start:] == [".package-lock.json"]:
                    continue
                end = start + (2 if relative[start].startswith("@") else 1)
                require(end < len(relative), "invalid bundled package path")
                dest = nested.setdefault("/".join(relative[:end]), {})
                relative = relative[end:]
            path = "/".join(relative)
            if not (path == "package.json" or LICENSE.fullmatch(parts[-1])
                    or NOTICE.fullmatch(parts[-1]) or re.match(r"licenses?/", path, re.I)):
                continue
            require(path not in dest and 0 < entry.size <= min(8 * MIB, remaining), "invalid notice")
            data = raw[entry.offset_data:entry.offset_data + entry.size]
            require(b"\0" not in data and data.decode("utf-8-sig").strip(), "invalid notice")
            dest[path] = data
            remaining -= entry.size
        require(len(raw) >= source.offset + 1024 and not any(memoryview(raw)[source.offset:]),
                "unexpected tar suffix")
    require("package.json" in records, "missing manifest")
    return records


def manifest_source(package):
    """Report publisher claims verbatim, without resolving refs or asserting a source match."""
    repository = package.get("repository")
    directory = None
    if isinstance(repository, dict):
        directory = repository.get("directory")
        repository = repository.get("url")
    # Exclude credentials, URL parameters and local paths from review material.
    if not (isinstance(repository, str) and len(repository) <= 1024
            and re.fullmatch(r"(?:(?:(?:git\+)?https?|git)://[a-zA-Z0-9.-]+/|"
                             r"(?:github|gitlab|bitbucket):)?[a-zA-Z0-9_.-]+(?:/[a-zA-Z0-9_.-]+)+",
                             repository)
            and not any(part in (".", "..") for part in repository.split("/"))):
        repository = None
    if not (isinstance(directory, str) and len(directory) <= 512
            and re.fullmatch(r"[a-zA-Z0-9_@./-]+", directory)
            and not any(part in ("", ".", "..") for part in directory.split("/"))):
        directory = None
    head = package.get("gitHead")
    if not (isinstance(head, str) and re.fullmatch(r"[0-9a-fA-F]{40}(?:[0-9a-fA-F]{24})?", head)
            and head.strip("0")):
        head = None
    return dict(repository=repository, directory=directory, gitHead=head)


def bundled_packages(nested):
    # These are archive observations. Do not follow pnpm links, infer an
    # installed state, or treat a dependency's license as its parent's.
    details, notices = [], {}
    for prefix, files in sorted(nested.items()):
        name = prefix.rsplit("node_modules/", 1)[-1]
        item = dict(path=prefix, name=name, gaps=[], notices=[])
        manifest = files.pop("package.json", None)
        if manifest is None:
            item["gaps"].append("missing_manifest")
        else:
            package = json.loads(manifest.decode("utf-8-sig"), object_pairs_hook=unique_object)
            require(isinstance(package, dict) and package.get("name") == name
                    and isinstance(package.get("version"), str) and package["version"].strip(),
                    "bundled package identity mismatch")
            declaration = package.get("license")
            if not isinstance(declaration, str) or declaration.strip().upper() in ("", "UNLICENSED"):
                item["gaps"].append("missing_or_restricted_declaration")
                declaration = None
            item.update(version=package["version"], declared_license=declaration,
                        manifest_sha256=sha(manifest), **manifest_source(package))
        if not any("/" not in path and LICENSE.fullmatch(path) for path in files):
            item["gaps"].append("missing_root_license")
        for path, data in sorted(files.items()):
            full = prefix + "/" + path
            notices[full] = data
            item["notices"].append(full)
        details.append(item)
    return details, notices


def compare(cache, row, installed):
    integrity = row["integrity"]
    path = cache / (sha(integrity.encode()) + ".tgz")
    if not path.exists() and not path.is_symlink():
        return "archive_missing"
    blob = read(path, 128 * MIB)
    if "sha512-" + base64.b64encode(hashlib.sha512(blob).digest()).decode() != integrity:
        return "archive_integrity_mismatch"
    nested = {}
    files = members(blob, row["name"], nested, row["version"])
    manifest = files.pop("package.json")
    package = json.loads(manifest.decode("utf-8-sig"), object_pairs_hook=unique_object)
    if not isinstance(package, dict) or package.get("name") != row["name"] or package.get("version") != row["version"]:
        return "archive_identity_mismatch"
    # bundled_packages consumes the manifests. Keep the exact member from
    # the SRI-verified parent only until the declaration is extracted.
    pinned = row["key"] == OXIDE and integrity == OXIDE_SRI
    raw = nested.get(WASM_PATH, {}).get("package.json") if pinned else None
    details, notices = bundled_packages(nested)
    if pinned:
        require(raw is not None and sha(raw) == WASM_MANIFEST, "changed wasm-util manifest")
        child = next(item for item in details if item["path"] == WASM_PATH)
        matches = WASM_LICENSE.findall(raw)
        require(len(matches) == 1, "missing or ambiguous bundled declaration")
        child["archive_review"] = declaration_review(row, child, matches[0].decode("ascii"))
    row["archive_manifest"] = dict(sha256=sha(manifest), **manifest_source(package))
    license_id = package.get("license")
    if not isinstance(license_id, str):
        license_id = None
    if row["installed"]:
        if row.get("package_sha256") != sha(manifest) or row.get("declared_license") != license_id:
            return "archive_manifest_mismatch"
        if installed != files:
            return "archive_notice_mismatch"
    elif row["optional"]:
        # Retain installed=false. Supplement only the verified registry text.
        row.update(package_sha256=sha(manifest), declared_license=license_id)
        installed.update(sorted(files.items()))
    else:
        return "not_installed"
    if details or "locked_bundles" in row:
        row["archive_bundles"] = details
        installed.update(notices)
    return None


def verify(input_dir: Path, cache: Path, out: Path):
    for directory in (input_dir, cache, out.parent):
        snapshot(directory, folder=True)
        require(Path(os.path.abspath(directory)) == directory.resolve(strict=True), "redirected directory")
    report, records = inputs(input_dir)
    rows, gaps = report["packages"], report["gaps"]
    known = {(g.get("key"), g["reason"]) for g in gaps}
    covered = set()
    bundled = set()
    checked = True
    text = bytearray()
    for row in rows:
        key = row["key"]
        files = records.pop(key)
        row.pop("archive_manifest", None)

        def gap(reason):
            if (key, reason) not in known:
                gaps.append(dict(key=key, reason=reason))
                known.add((key, reason))

        try:
            issue = compare(cache, row, files)
        except (OSError, ValueError, EOFError, tarfile.TarError, zlib.error, RecursionError, OverflowError):
            issue = "archive_invalid"
        if issue:
            checked = False
            gap(issue)
        else:
            if "archive_bundles" in row:
                details = row["archive_bundles"]
                expected = {"node_modules/" + name for name in row.get("locked_bundles", [])}
                actual = {item["path"] for item in details}
                if not expected or expected != actual:
                    gap("bundled_dependency_set_mismatch")
                elif all(not item["gaps"] for item in details):
                    bundled.add(key)
                if any(item["gaps"] for item in details):
                    gap("bundled_license_incomplete")
            declaration = (row["declared_license"] or "").strip()
            if not declaration or declaration.upper() == "UNLICENSED":
                gap("license_declaration_missing_or_restricted")
            if not any("/" not in name and LICENSE.fullmatch(name) for name in files):
                gap("root_license_missing")
            elif not row["installed"] and row["optional"]:
                covered.add(key)
        row["notices"] = []
        for name, data in files.items():
            row["notices"].append(dict(path=name, bytes=len(data), sha256=sha(data)))
            text.extend(header(row, name) + data + b"\n\n")
            require(len(text) <= 128 * MIB, "combined notices too large")
    gaps = [g for g in gaps if not (g["reason"] == "optional_not_installed" and g.get("key") in covered)
            and not (g["reason"] == "bundled_dependencies_need_review" and g.get("key") in bundled)]
    report.update(archive_integrity_checked=checked, notices_sha256=sha(text),
                  gaps=gaps, summary=summary(rows, gaps))
    result = encode(report)
    require(len(result) <= 64 * MIB, "combined inventory too large")
    out.mkdir(mode=0o700)
    for name, data in (("frontend.txt", text), ("frontend.json", result)):
        with os.fdopen(os.open(out / name, os.O_WRONLY | os.O_CREAT | os.O_EXCL
                               | getattr(os, "O_BINARY", 0), 0o600), "wb") as stream:
            stream.write(data)
    return dict(archive_integrity_checked=checked, **report["summary"])


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    for flag in ("--input", "--cache", "--out"):
        parser.add_argument(flag, type=Path, required=True)
    args = parser.parse_args()
    print(json.dumps(verify(args.input, args.cache, args.out)))
