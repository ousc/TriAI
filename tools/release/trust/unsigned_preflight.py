"""Offline unsigned input check only. No approval, credential or signing operation.

Supply a read-only ROOT with internal/, actions/ and handoff/ as documented in
trust/README.md. All three policies are independent control-plane snapshots
outside ROOT. Here actions-policy.policy_sha256 binds the raw candidate policy,
never a signing policy. The two policy schemas are deliberately disjoint.
"""
import argparse
from pathlib import Path
import sys
import time
import zipfile
import zlib

if __package__:
    from . import actions, handoff, isolation
else:
    # Support python3 -I -B without importing from the evidence directory.
    sys.path.insert(0, str(Path(__file__).resolve().parent))
    import actions
    import handoff
    import isolation

from build_identity import check
from verify_artifacts import check_commit, snapshot


def _candidate(root, policy, now):
    candidate = isolation.external(root, policy)
    isolation.fields(candidate, "issued_at expires_at event ref protected created tag_oid "
                     "commit main_ancestor unpublished version run_id attempt internal_sha256")
    isolation.fresh(candidate["issued_at"], candidate["expires_at"], now)
    isolation.equal(candidate["event"], "push")
    isolation.equal(candidate["ref"], "refs/tags/v" + candidate["version"])
    for flag in ("protected", "created", "main_ancestor", "unpublished"):
        isolation.equal(candidate[flag], True)
    for field in ("tag_oid", "commit"):
        check_commit(candidate[field])
    isolation.equal(len(candidate["tag_oid"]), len(candidate["commit"]))
    builds = isolation.bound(root / "internal/builds.json", candidate["internal_sha256"])
    check(root, "internal", candidate["commit"], candidate["version"],
          candidate["run_id"], candidate["attempt"])
    # The producer downloads these IDs via a JavaScript action.
    isolation.require(all(row["artifact_id"] < 2**53 for row in builds))
    return candidate


def _archives(root, policy, actions_policy, now):
    actions._verify_archives(root, policy, actions_policy, now, _candidate)


def _stamps(root):
    """Reject replacement of an earlier input while a later ZIP is checked."""
    stamps = {}
    for folder in (root, root / "internal", root / "internal/installers",
                   root / "actions", root / "handoff"):
        stamps[folder] = snapshot(folder, folder=True)
    for name, count in (("internal/installers", 5), ("actions", 11), ("handoff", 2)):
        for i, path in enumerate((root / name).iterdir()):
            isolation.require(i < count)
            isolation.regular(path)
            stamps[path] = snapshot(path)
    return stamps


def audit(root, candidate_policy, actions_policy, handoff_policy, now):
    """Check six unsigned artifacts. This is never a signing-job audit."""
    before = _stamps(root)
    for path in (candidate_policy, actions_policy, handoff_policy):
        isolation.external(root, path)
    handoff._verify_handoff(root, candidate_policy, actions_policy, handoff_policy, now, _archives)
    isolation.equal(_stamps(root), before)


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("root", type=Path)
    for key in ("candidate-policy", "actions-policy", "handoff-policy"):
        parser.add_argument("--" + key, type=Path, required=True)
    args = parser.parse_args(argv)
    try:
        audit(args.root, args.candidate_policy, args.actions_policy, args.handoff_policy,
              int(time.time()))
    except isolation.BLOCKED + (zipfile.BadZipFile, RuntimeError, OverflowError, EOFError, zlib.error):
        print("Unsigned inputs blocked. No permissions granted.", file=sys.stderr)
        return 3
    print("Six unsigned inputs matched. No permissions granted.")
    return 0


if __name__ == "__main__":
    sys.exit(main())
