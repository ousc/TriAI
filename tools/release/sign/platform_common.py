"""Structural checks over independent verifier reports, without invoking any tool."""
from pathlib import PurePosixPath
import re

INVENTORY = {"name", "target", "version", "commit", "size", "sha256"}
BUILD = INVENTORY | {"stage", "run_id", "attempt", "artifact_id"}


def require(condition, message):
    if not condition:
        raise ValueError(message)


def fields(value, names):
    require(isinstance(value, dict) and value.keys() == set(names), "unexpected report fields")


def text(value):
    require(isinstance(value, str) and value and value == value.strip() and value.isprintable(),
            "expected non-empty text")
    return value


def sha(value):
    require(re.fullmatch("[0-9a-f]{64}", text(value)), "invalid SHA-256")
    return value


def filename(value):
    name = text(value)
    require(not any(p in ("", ".", "..") for p in name.split("/")) and
            "\\" not in name and ":" not in name, "expected a relative inventory path")
    return name


def match(row, expected, columns):
    fields(row, columns)
    require(all(type(row[key]) is type(expected[key]) and row[key] == expected[key] for key in columns),
            "artifact binding mismatch")


def metadata(build):
    fields(build, BUILD)
    name = filename(build["name"])
    require("/" not in name, "expected a basename")
    sha(build["sha256"])
    require(all(type(build[key]) is int and build[key] > 0
                for key in ("size", "artifact_id", "run_id", "attempt")), "bad build counter")
    commit = text(build["commit"])
    require(re.fullmatch("[a-f0-9]{40}(?:[a-f0-9]{24})?", commit) and commit.strip("0"),
            "invalid commit")
    require(build["stage"] == "final", "non-final input")
    return text(build["target"]), PurePosixPath(name).suffix


def group(builds, targets):
    require(isinstance(builds, (list, tuple)) and len(builds) == len(targets), "wrong artifact count")
    require({metadata(b) for b in builds} == targets, "wrong architecture or package type")
    require(len({(b["commit"], text(b["version"]), b["run_id"], b["attempt"]) for b in builds}) == 1,
            "mixed workflow attempts")
    require(len({b["artifact_id"] for b in builds}) == len(builds), "repeated artifact ID")
    return {b["name"]: b for b in builds}


def envelope(report, builds, identity, platform, targets):
    expected = group(builds, targets)
    fields(report, ["platform", "independent", "offline", "signing_access", "identity", "builds", "result"])
    require(report["platform"] == platform and report["independent"] is True and report["offline"] is True
            and report["signing_access"] is False, "independent offline review required")
    require(text(identity) == report["identity"], "unknown signer")
    require(isinstance(report["builds"], list), "expected a build list")
    for row in report["builds"]:
        fields(row, BUILD)
        build = expected.pop(filename(row["name"]), None)
        require(build is not None, "unrecognized or duplicate artifact")
        match(row, build, BUILD)
    require(not expected, "incomplete build set")
    return report["result"]


def inventory(rows, target):
    # Independently enumerate the mounted image or unpacked installer, then
    # require exactly one system receipt for every entry. Do not walk any path.
    require(isinstance(rows, list) and rows, "missing component inventory")
    files = {}
    roles = set()
    for item in rows:
        fields(item, ["path", "sha256", "target", "role"])
        path = filename(item["path"])
        role = text(item["role"])
        require(role in ("cli", "daemon", "analyzer", "desktop", "library", "helper"),
                "unknown component type")
        require(item["target"] == target and path.casefold() not in files, "wrong or repeated component")
        sha(item["sha256"])
        roles.add(role)
        files[path.casefold()] = item
    require({"cli", "daemon", "analyzer", "desktop"} <= roles, "missing required program")
    return files


def consume(files, receipt):
    name = filename(receipt["path"])
    item = files.pop(name.casefold(), None)
    require(item is not None and item["path"] == name and item["sha256"] == receipt["sha256"],
            "component mismatch")
    return item
