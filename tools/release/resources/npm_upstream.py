"""Offline, version-bound review material for missing npm root licenses."""
import hashlib
import json
import re

from inventory import encode, regular, require, snapshot
from verify_artifacts import unique_object

FIELDS = {"name", "version", "integrity", "repo", "ref", "path", "sha", "sha256", "file", "tag"}


def read(folder, name):
    snapshot(folder, folder=True)
    path = regular(folder, name)
    before = snapshot(path)
    require(before[2] <= 1024 * 1024, "oversized npm upstream file")
    raw = path.read_bytes()
    require(snapshot(path) == before and len(raw) == before[2] and b"\0" not in raw
            and raw.decode("utf-8").strip(), "changed or invalid npm upstream file")
    return raw


def validate(pin, row, integrity, raw):
    require(isinstance(pin, dict) and set(pin) == FIELDS
            and all(isinstance(pin[k], str) for k in FIELDS - {"tag"})
            and pin["integrity"] == integrity
            and all(pin[k] == row[k] for k in ("name", "version"))
            and re.fullmatch(r"[a-zA-Z0-9_-]+/[a-zA-Z0-9_-][a-zA-Z0-9_.-]*", pin["repo"])
            and re.fullmatch("[0-9a-f]{40}", pin["ref"]) and pin["ref"].strip("0")
            and re.fullmatch(r"[a-zA-Z0-9_./+-]+", pin["path"])
            and not any(p in ("", ".", "..") for p in pin["path"].split("/"))
            and re.fullmatch(r"[a-zA-Z0-9_-][a-zA-Z0-9_.-]*", pin["file"]),
            "invalid npm upstream identity")
    tag = pin["tag"]
    require(tag is None or (isinstance(tag, str) and re.fullmatch(r"[a-zA-Z0-9_@./+-]+", tag)
                            and tag.endswith(pin["version"]) and ".." not in tag),
            "unexpected npm version tag")
    source = row.get("archive_manifest", row)
    if source["repository"]:
        origin = re.sub(r"^(?:(?:git[+])?https?|git)://github[.]com/|^github:", "",
                        source["repository"], flags=re.I).split("/tree/")[0].rstrip("/").removesuffix(".git")
        require(origin.casefold() == pin["repo"].casefold(), "npm repository mismatch")
    if source["gitHead"]:
        require(source["gitHead"].lower() == pin["ref"], "npm gitHead mismatch")
    blob = b"blob " + str(len(raw)).encode("ascii") + b"\0" + raw
    require(hashlib.sha256(raw).hexdigest() == pin["sha256"]
            and hashlib.sha1(blob, usedforsecurity=False).hexdigest() == pin["sha"],
            "npm license bytes do not match the recorded Git blob")


def title(pin):
    return f"npm {pin['name']}@{pin['version']} / {pin['repo']}#{pin['ref']} / {pin['path']}"


def archived(pin):
    return "upstream/npm-" + pin["sha256"] + ".LICENSE"


def attach(folder, report, files, native):
    """Preserve every missing_root_license observation, even after attaching a candidate."""
    from npm_archives import check_lock
    require(report["archive_integrity_checked"] is True, "verified npm archives required")
    check_lock(report, audited=True)
    missing = {gap["key"] for gap in report["gaps"] if gap["reason"] == "root_license_missing"}
    rows = []
    for row in report["packages"]:
        row.pop("upstream_review", None)
        if row["key"] in missing:
            rows.append((row, row))
        for child in row.get("archive_bundles", []):
            child.pop("upstream_review", None)
            if "missing_root_license" in child["gaps"]:
                rows.append((row, child))
    index = folder / "sources.json"
    if index.exists() or index.is_symlink():
        pins = json.loads(read(folder, "sources.json"), object_pairs_hook=unique_object)
        require(isinstance(pins, list), "expected npm source list")
        seen = set()
        for pin in pins:
            require(isinstance(pin, dict) and set(pin) == FIELDS, "invalid npm source fields")
            require(isinstance(pin["file"], str)
                    and re.fullmatch(r"[a-zA-Z0-9_-][a-zA-Z0-9_.-]*", pin["file"]),
                    "invalid npm upstream filename")
            matches = [(parent, item) for parent, item in rows
                       if parent["integrity"] == pin["integrity"]
                       and item["name"] == pin["name"] and item.get("version") == pin["version"]]
            require(matches, "stale or unrelated npm license pin")
            raw = read(folder, pin["file"])
            for parent, item in matches:
                validate(pin, item, parent["integrity"], raw)
                item.setdefault("upstream_review", []).append(pin)
            identity = (pin["name"], pin["version"], pin["integrity"], pin["path"])
            require(identity not in seen, "duplicate npm upstream source")
            seen.add(identity)
            files[archived(pin)] = raw
            native.append((title(pin), raw))
    files["npm-missing.json"] = encode([
        dict(key=parent["key"], integrity=parent["integrity"], path=item.get("path"),
             name=item["name"], version=item.get("version"), declared_license=item.get("declared_license"),
             archive_manifest=item.get("archive_manifest") or {
                 "sha256": item.get("manifest_sha256"), "repository": item.get("repository"),
                 "directory": item.get("directory"), "gitHead": item.get("gitHead")},
             upstream_review=item.get("upstream_review", []))
        for parent, item in rows
    ])
    report["summary"]["upstream_review"] = sum(bool(item.get("upstream_review")) for _, item in rows)
    files["frontend.json"] = encode(report)


def verify_inclusion(review, row, dependencies):
    for package in [row, *row.get("archive_bundles", [])]:
        for pin in package.get("upstream_review", []):
            require(re.fullmatch("[0-9a-f]{64}", pin["sha256"]), "invalid npm upstream digest")
            raw = read(review, archived(pin))
            validate(pin, package, row["integrity"], raw)
            require(title(pin).encode() + b"\n\n" + raw in dependencies, "missing npm upstream notice")
