"""Read-only audit of an externally authenticated signing-job receipt.

No workflow execution, environment inspection, credential access or signing.
"""
import argparse
from pathlib import Path
import re
import sys
import time

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from build_identity import check, load
from verify_artifacts import check_commit, digest, snapshot

STEPS = ("verify-candidate", "verify-artifacts", "seal", "verify-output")
BLOCKED = (OSError, ValueError, TypeError, KeyError, IndexError, AttributeError, RecursionError)


def require(condition):
    if not condition:
        raise ValueError("untrusted or incomplete evidence")


def fields(obj, names):
    require(isinstance(obj, dict) and set(obj) == set(names.split()))


def text(value):
    require(isinstance(value, str) and value and value == value.strip())


def separate_environments(*names):
    # GitHub environment names are case insensitive. The two rehearsal jobs
    # run repository code, so neither may double as a release environment.
    seen = {"rehearsal-sign", "rehearsal-final"}
    for name in names:
        text(name)
        require(name.casefold() not in seen)
        seen.add(name.casefold())


def regular(path):
    require(not path.is_symlink() and path.is_file() and path.stat().st_nlink == 1
            and path.stat().st_size > 0)


def directory(path):
    require(path.is_dir() and not path.is_symlink())


def external(root, path):
    regular(path)
    require(root.resolve() not in path.resolve().parents)
    return load(path)


def bound(path, expected):
    regular(path)
    before = snapshot(path)
    require(before[2] <= 65536)
    require(digest(path) == expected)
    value = load(path)
    equal(snapshot(path), before)
    return value


def fresh(issued, expires, now):
    require(all(type(value) is int for value in (issued, expires, now)))
    require(0 < issued <= now < expires)


def equal(actual, expected):
    require(type(actual) is type(expected) and actual == expected)


def audit(root, policy, now):
    """Policy comes from the protected control plane, outside the run tree."""
    directory(root)
    records = (policy, root / "internal/builds.json", root / "internal/inventory.json",
               root / "sign-job.json", root / "sign-steps.json")
    before = [snapshot(path) for path in records]
    expected = external(root, policy)
    fields(expected, "commit version tag_oid run_id attempt approval_id reviewer "
           "sign_environment publish_environment steps_sha256 internal_sha256 "
           "job_sha256 issued_at expires_at")
    fresh(expected["issued_at"], expected["expires_at"], now)
    for key in ("reviewer", "approval_id", "sign_environment", "publish_environment"):
        text(expected[key])
    separate_environments(expected["sign_environment"], expected["publish_environment"])
    check_commit(expected["tag_oid"])
    require(len(expected["tag_oid"]) == len(expected["commit"]))
    check(root, "internal", expected["commit"], expected["version"],
          expected["run_id"], expected["attempt"])
    builds = bound(root / "internal" / "builds.json", expected["internal_sha256"])
    require(all(item["artifact_id"] < 2**53 for item in builds))
    job = bound(root / "sign-job.json", expected["job_sha256"])
    fields(job, "event ref protected created tag_oid commit main_ancestor unpublished "
           "run_id attempt environment approved approval_id reviewer credentials_available "
           "permissions pr_cache source_checkout hooks dependency_install inputs steps_sha256")
    for key in ("tag_oid", "commit", "run_id", "attempt", "approval_id", "reviewer",
                "steps_sha256"):
        equal(job[key], expected[key])
    require(job["event"] == "push" and job["ref"] == "refs/tags/v" + expected["version"])
    require(job["environment"] == expected["sign_environment"])
    for key in ("protected", "created", "main_ancestor", "unpublished", "approved",
                "credentials_available"):
        require(job[key] is True)
    for key in ("pr_cache", "source_checkout", "hooks", "dependency_install"):
        require(job[key] is False)
    permissions = job["permissions"]
    require(isinstance(permissions, dict) and set(permissions) <= {"contents", "actions"}
            and all(v == "read" for v in permissions.values()))
    require(isinstance(job["inputs"], list) and len(job["inputs"]) == 5)
    by_id = {build["artifact_id"]: build for build in builds}
    for item in job["inputs"]:
        fields(item, "artifact_id target sha256 run_id attempt commit")
        require(type(item["artifact_id"]) is int)
        source = by_id.pop(item["artifact_id"])
        for field in item:
            equal(item[field], source[field])
    require(not by_id)
    steps = bound(root / "sign-steps.json", expected["steps_sha256"])
    require(isinstance(steps, list) and len(steps) == len(STEPS))
    for name, step in zip(STEPS, steps):
        fields(step, "name action")
        require(step["name"] == name)
        # Only immutable approved action references, never a local path or shell.
        require(isinstance(step["action"], str) and re.fullmatch(
            r"[A-Za-z0-9_-]+/[A-Za-z0-9_-]+@[0-9a-f]{40}", step["action"]))
        action, revision = step["action"].split("@")
        check_commit(revision)
        # Reject direct build steps even when the receipt labels them as
        # verification and claims checkout/cache/install were disabled.
        owner, repo = action.casefold().split("/")
        if owner == "actions":
            require(repo not in {"checkout", "cache", "github-script"}
                    and not repo.startswith("setup-"))
    equal([snapshot(path) for path in records], before)
    return expected


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("root", type=Path)
    parser.add_argument("--policy", type=Path)
    args = parser.parse_args(argv)
    try:
        require(args.policy is not None)
        audit(args.root, args.policy, int(time.time()))
    except BLOCKED:
        print("Isolation audit blocked. No permissions granted.", file=sys.stderr)
        return 3
    print("Isolation records consistent. No permissions granted.")
    return 0


if __name__ == "__main__":
    sys.exit(main())
