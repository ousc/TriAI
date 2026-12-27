"""Offline, plan-only review of one macOS reader signing operation.

Use a protected host and independently supply the SHA-256 of a read-only
authorization record, Team ID, SHA-256 of the DER Developer ID Application
leaf certificate, and target triple. The record has exactly these fields:
schema (triai-reader-signing/1), approval_id, commit, version, target,
identifier, team, developer_id_sha256, reader_sha256.

The offline environment cannot obtain a trusted signing timestamp. No file is
created, no credential is looked up and no signing command is executed. Exit 0
means only that a plan was emitted. Never consume this output as a reader pin.
"""
import argparse
import json
import os
from pathlib import Path
import platform
import re
import stat
import struct
import sys

sys.path.insert(0, str(Path(__file__).resolve().parents[2]))
from macos.host_preflight import clean_suffix, inspect_image
from sign.macos.inspect_bundle import READER_ID, trusted
from sign.macos.reader_pin import TARGETS
from sign.platform_common import fields, require, sha, text
from verify_artifacts import check_commit, digest, snapshot


def canonical(path):
    require(path.is_absolute() and str(path).isprintable()
            and path.resolve(strict=True) == path, "expected canonical absolute path")


def destination(output):
    require(output.is_absolute() and output.name == "triai-reader", "wrong reader destination")
    canonical(output.parent)
    parent = output.parent.stat()
    require(stat.S_ISDIR(parent.st_mode) and parent.st_uid == os.geteuid()
            and stat.S_IMODE(parent.st_mode) == 0o700, "private destination directory required")
    try:
        output.lstat()
    except FileNotFoundError:
        return
    raise ValueError("output already exists")


def plan(reader, output, approval, approval_sha256, team, developer_id_sha256, target):
    require(sys.platform == "darwin" and TARGETS.get(platform.machine()) == target
            and target in TARGETS.values(), "matching native macOS required")
    require(re.fullmatch(r"[A-Z0-9]{10}", team), "invalid Team ID")
    canonical(reader)
    canonical(approval)
    destination(output)
    record = trusted(approval, sha(approval_sha256))
    fields(record, ["schema", "approval_id", "commit", "version", "target", "identifier",
                    "team", "developer_id_sha256", "reader_sha256"])
    require(record["schema"] == "triai-reader-signing/1" and record["identifier"] == READER_ID
            and record["target"] == target and record["team"] == team
            and record["developer_id_sha256"] == sha(developer_id_sha256),
            "authorization does not match the independent policy")
    check_commit(record["commit"])
    text(record["approval_id"])
    require(re.fullmatch(r"[0-9]+\.[0-9]+\.[0-9]+", text(record["version"])), "bad version")
    before = snapshot(reader)
    meta = reader.lstat()
    require(meta.st_nlink == 1 and meta.st_mode & 0o100 and not meta.st_mode & 0o6022
            and digest(reader) == sha(record["reader_sha256"]), "unapproved reader input")
    image = inspect_image(reader, target, 14 << 16)
    require(image["kind"] == "executable" and not image["rpaths"]
            and image["sha256"] == record["reader_sha256"], "wrong executable")
    require("/usr/lib/libSystem.B.dylib" in image["loads"] and all(
        name.startswith(("/usr/lib/", "/System/Library/Frameworks/"))
        and clean_suffix(name[1:]) and not re.search(r"lib(?:stdc\+\+|c\+\+|lbug|ladybug)", name, re.I)
        for name in image["loads"]), "unexpected reader dependencies")
    canonical(reader)
    destination(output)
    require(snapshot(reader) == before and trusted(approval, approval_sha256) == record,
            "inputs changed during planning")
    return {
        "schema": "triai-reader-signing-plan/1",
        "scope": "review-only",
        "blocked_by": "trusted-signing-timestamp-unavailable-offline",
        "executed": False,
        "release_authorized": False,
        "approval_sha256": approval_sha256,
        "approval_id": record["approval_id"],
        "commit": record["commit"],
        "version": record["version"],
        "target": target,
        "steps": [
            {"operation": "recheck-authorization-and-copy-exclusively", "input": str(reader),
             "output": str(output), "required_sha256": image["sha256"]},
            {"operation": "sign-copy-only", "identifier": READER_ID, "team": team,
             "developer_id_sha256": developer_id_sha256, "hardened_runtime_required": True,
             "trusted_timestamp_required": True},
            {"operation": "verify-leaf-certificate-and-trusted-timestamp",
             "required_der_sha256": developer_id_sha256},
            {"operation": "verify-and-extract-pin", "tool": "reader_pin.py",
             "reader": str(output), "team": team, "target": target,
             "required_fields": ["target", "team", "identifier", "cdhash", "sha256"]},
        ],
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__, allow_abbrev=False)
    parser.add_argument("reader", type=Path)
    parser.add_argument("output", type=Path, help="planned new triai-reader in a private directory")
    parser.add_argument("--approval", type=Path, required=True)
    parser.add_argument("--approval-sha256", required=True)
    parser.add_argument("--team", required=True)
    parser.add_argument("--developer-id-sha256", required=True)
    parser.add_argument("--target", choices=TARGETS.values(), required=True)
    args = parser.parse_args()
    try:
        result = plan(**vars(args))
    except (OSError, RuntimeError, ValueError, TypeError, KeyError, struct.error):
        print("Reader planning blocked. No signing performed.", file=sys.stderr)
        return 3
    print(json.dumps(result, sort_keys=True, separators=(",", ":")))
    return 0


if __name__ == "__main__":
    sys.exit(main())
