"""Audit the complete unsigned bundle handoff offline. Never grants permissions."""
import argparse
from pathlib import Path
import re
import stat
import sys
import time
import zipfile
import zlib

if __package__:
    from . import actions, isolation
else:
    import actions
    import isolation

from internal_archives import directory
from verify_artifacts import digest, snapshot

equal = isolation.equal
require = isolation.require


def verify_inventory(path, artifact, outputs, internal):
    isolation.regular(path)
    before = snapshot(path)
    equal(artifact["size_in_bytes"], before[2])
    equal(artifact["digest"], "sha256:" + outputs["inventory_zip_sha256"])
    equal(digest(path), outputs["inventory_zip_sha256"])
    expected = {"builds.json": outputs["internal_sha256"],
                "inventory.json": outputs["inventory_sha256"]}
    with zipfile.ZipFile(path) as archive:
        members = archive.infolist()
        require(len(members) == 2)
        for member in members:
            name = member.filename
            equal(member.orig_filename, name)
            pin = expected.pop(name)
            require(not member.is_dir() and not member.flag_bits & 1
                    and stat.S_IFMT(member.external_attr >> 16) in (0, stat.S_IFREG)
                    and member.compress_type in (zipfile.ZIP_STORED, zipfile.ZIP_DEFLATED))
            local = internal / name
            isolation.bound(local, pin)
            equal(member.file_size, snapshot(local)[2])
            require(0 < member.file_size <= 65536)
            with archive.open(member) as stream, local.open("rb") as original:
                for block in iter(lambda: original.read(8192), b""):
                    equal(stream.read(len(block)), block)
                require(not stream.read(1))
    require(not expected)
    equal(snapshot(path), before)


def audit(root, policy, actions_policy, handoff_policy, now):
    """Bind the sixth artifact to the same authenticated run as the five installers."""
    _verify_handoff(root, policy, actions_policy, handoff_policy, now, actions.audit)


def _verify_handoff(root, policy, actions_policy, handoff_policy, now, verify_archives):
    """Keep the six archives and all three external inputs bound during inspection."""
    internal = root / "internal"
    source = root / "handoff"
    paths = [policy, actions_policy, handoff_policy, root / "actions/run.json",
             internal / "builds.json", internal / "inventory.json"]
    before = [snapshot(path) for path in paths]
    pins = isolation.external(root, handoff_policy)
    isolation.fields(pins, "issued_at expires_at actions_policy_sha256 artifact_sha256 outputs")
    isolation.fresh(pins["issued_at"], pins["expires_at"], now)
    equal(digest(actions_policy), pins["actions_policy_sha256"])
    verify_archives(root, policy, actions_policy, now)
    upstream = isolation.external(root, actions_policy)
    expected = isolation.external(root, policy)
    run = isolation.bound(root / "actions/run.json", upstream["run_sha256"])
    outputs = pins["outputs"]
    isolation.fields(outputs, "inventory_id inventory_zip_sha256 internal_sha256 "
                     "inventory_sha256 run_id attempt commit version")
    # GitHub workflow_call outputs are strings, including numeric identifiers.
    for key in ("run_id", "attempt", "commit", "version", "internal_sha256"):
        equal(outputs[key], str(expected[key]))
    key = outputs["inventory_id"]
    require(re.fullmatch("[1-9][0-9]{0,15}", key) and int(key) < 2**53)
    require(key not in upstream["artifacts_sha256"])
    directory(source, {key + ".json", key + ".zip"})
    artifact = isolation.bound(source / (key + ".json"), pins["artifact_sha256"])
    equal(artifact["id"], int(key))
    equal(artifact["expired"], False)
    equal(artifact["name"], "internal-inventory-{run_id}-{attempt}".format(**outputs))
    require(actions.timestamp(run["run_started_at"]) <= actions.timestamp(artifact["created_at"])
            <= pins["issued_at"] and now < actions.timestamp(artifact["expires_at"]))
    origin = artifact["workflow_run"]
    for field in ("id", "head_sha", "head_branch"):
        equal(origin[field], run[field])
    for field in ("repository_id", "head_repository_id"):
        equal(origin[field], upstream["repository_id"])
    for obj in (artifact, origin):
        if "run_attempt" in obj:
            equal(obj["run_attempt"], run["run_attempt"])
    verify_inventory(source / (key + ".zip"), artifact, outputs, internal)
    equal([snapshot(path) for path in paths], before)


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("root", type=Path)
    for key in ("policy", "actions-policy", "handoff-policy"):
        parser.add_argument("--" + key, type=Path, required=True)
    args = parser.parse_args(argv)
    try:
        audit(args.root, args.policy, args.actions_policy, args.handoff_policy, int(time.time()))
    except isolation.BLOCKED + (zipfile.BadZipFile, RuntimeError, OverflowError, EOFError, zlib.error):
        print("Bundle handoff blocked. No permissions granted.", file=sys.stderr)
        return 3
    print("Six archived artifacts matched. No permissions granted.")
    return 0


if __name__ == "__main__":
    sys.exit(main())
