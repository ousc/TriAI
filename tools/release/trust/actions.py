"""Cross-check offline GitHub Actions REST snapshots and original ZIPs. No grants."""
import argparse
from datetime import datetime
import hashlib
from pathlib import Path
import re
import stat
import sys
import time
import zipfile
import zlib

if __package__:
    from . import isolation
else:
    import isolation

from internal_archives import directory
from verify_artifacts import digest, snapshot

require = isolation.require
equal = isolation.equal


def timestamp(value):
    require(isinstance(value, str) and re.fullmatch(
        r"[0-9]{4}-[0-9]{2}-[0-9]{2}T[0-9]{2}:[0-9]{2}:[0-9]{2}(?:\.[0-9]+)?Z", value))
    return datetime.fromisoformat(value[:-1] + "+00:00").timestamp()


def verify_zip(path, artifact, build):
    """GitHub hashes the container. The internal inventory hashes its sole member."""
    isolation.regular(path)
    before = snapshot(path)
    equal(artifact["size_in_bytes"], before[2])
    equal(artifact["digest"], "sha256:" + digest(path))
    with zipfile.ZipFile(path) as archive:
        member, = archive.infolist()
        equal(member.orig_filename, build["name"])
        equal(member.filename, build["name"])
        equal(member.file_size, build["size"])
        require(not member.is_dir() and not member.flag_bits & 1
                and stat.S_IFMT(member.external_attr >> 16) in (0, stat.S_IFREG)
                and member.compress_type in (zipfile.ZIP_STORED, zipfile.ZIP_DEFLATED))
        checksum = hashlib.sha256()
        remaining = build["size"]
        with archive.open(member) as stream:
            while remaining:
                chunk = stream.read(min(remaining, 1024 * 1024))
                require(chunk)
                remaining -= len(chunk)
                checksum.update(chunk)
            require(not stream.read(1))
        equal(checksum.hexdigest(), build["sha256"])
    equal(snapshot(path), before)


def audit(root, policy, actions_policy, now):
    # Signing callers always require the full protected-job receipt.
    _verify_archives(root, policy, actions_policy, now, isolation.audit)


def _verify_archives(root, policy, actions_policy, now, verify_policy):
    """Common offline evidence checks. The caller establishes the policy type."""
    pins = isolation.external(root, actions_policy)
    isolation.fields(pins, "issued_at expires_at repository repository_id workflow_id "
                     "workflow_path policy_sha256 run_sha256 artifacts_sha256")
    isolation.fresh(pins["issued_at"], pins["expires_at"], now)
    for key in ("repository_id", "workflow_id"):
        require(type(pins[key]) is int and pins[key] > 0)
    require(re.fullmatch(r"[\w.-]+/[\w.-]+", pins["repository"], re.ASCII))
    require(re.fullmatch(r"\.github/workflows/[\w.-]+\.ya?ml", pins["workflow_path"], re.ASCII))
    before = snapshot(policy)
    equal(digest(policy), pins["policy_sha256"])
    expected = verify_policy(root, policy, now)
    equal(snapshot(policy), before)
    builds = isolation.bound(root / "internal/builds.json", expected["internal_sha256"])
    ids = {str(build["artifact_id"]) for build in builds}
    hashes = pins["artifacts_sha256"]
    require(isinstance(hashes, dict) and set(hashes) == ids)
    source = root / "actions"
    directory(source, {"run.json"} | {key + ext for key in ids for ext in (".json", ".zip")})
    run = isolation.bound(source / "run.json", pins["run_sha256"])
    equal(run["id"], expected["run_id"])
    equal(run["run_attempt"], expected["attempt"])
    equal(run["workflow_id"], pins["workflow_id"])
    equal(run["path"], pins["workflow_path"])
    equal(run["event"], "push")
    equal(run["head_sha"], expected["commit"])
    equal(run["head_branch"], "v" + expected["version"])
    require((run["status"], run["conclusion"]) in
            (("in_progress", None), ("completed", "success")))
    for key in ("repository", "head_repository"):
        equal(run[key]["id"], pins["repository_id"])
        equal(run[key]["full_name"], pins["repository"])
    started = timestamp(run["run_started_at"])
    for build in builds:
        key = str(build["artifact_id"])
        artifact = isolation.bound(source / (key + ".json"), hashes[key])
        equal(artifact["id"], build["artifact_id"])
        equal(artifact["expired"], False)
        require(started <= timestamp(artifact["created_at"]) <= pins["issued_at"]
                and now < timestamp(artifact["expires_at"]))
        origin = artifact["workflow_run"]
        for field in ("id", "head_sha", "head_branch"):
            equal(origin[field], run[field])
        for field in ("repository_id", "head_repository_id"):
            equal(origin[field], pins["repository_id"])
        # Artifact responses can omit run_attempt. The approved upload ID,
        # attempt-specific bundle.yml name and latest run must agree together.
        for obj in (artifact, origin):
            if "run_attempt" in obj:
                equal(obj["run_attempt"], run["run_attempt"])
        suffix = "-deb" if build["name"].endswith(".deb") else ""
        equal(artifact["name"], "unsigned-installer-{run_id}-{attempt}-{target}".format(
            **build) + suffix)
        verify_zip(source / (key + ".zip"), artifact, build)


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("root", type=Path)
    parser.add_argument("--policy", type=Path, required=True)
    parser.add_argument("--actions-policy", type=Path, required=True)
    args = parser.parse_args(argv)
    try:
        audit(args.root, args.policy, args.actions_policy, int(time.time()))
    except isolation.BLOCKED + (zipfile.BadZipFile, RuntimeError, OverflowError, EOFError, zlib.error):
        print("Actions evidence blocked. No permissions granted.", file=sys.stderr)
        return 3
    print("Actions records and archives consistent. No permissions granted.")
    return 0


if __name__ == "__main__":
    sys.exit(main())
