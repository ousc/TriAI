"""Check the protected signing hand-off. Never signs or authorizes publication."""
import argparse
from pathlib import Path
import re
import sys

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from build_identity import check, load
from verify_artifacts import digest, snapshot

CHECKS = {
    "macos": ("application", "nested", "image", "notarized", "stapled"),
    "windows": ("installer", "executables", "libraries", "timestamp"),
    "linux": ("manifest", "both_formats"),
}
PLATFORM = {".dmg": "macos", ".exe": "windows", ".deb": "linux", ".AppImage": "linux"}


def require(value):
    if not value:
        raise ValueError("missing or inconsistent signing evidence")


def nonempty(value):
    return isinstance(value, str) and bool(value) and value.isprintable() and value == value.strip()


def same(left, right):
    return type(left) is type(right) and left == right


def build_set(root, stage, commit, version, run_id, attempt):
    source = root / stage / "builds.json"
    before = snapshot(source)
    check(root, stage, commit, version, run_id, attempt)
    records = load(source)
    require(snapshot(source)==before)
    return {(r["target"], Path(r["name"]).suffix): r for r in records}


def review(root, commit, version, run_id, attempt, trust):
    require(root.is_dir() and not root.is_symlink())
    # Trust is supplied out of band by the protected job, never read from an
    # installer, from the artifact directory or from the signature reports.
    require(trust is not None)
    trust_state = snapshot(trust)
    require(trust.stat().st_nlink == 1 and root.resolve() not in trust.resolve().parents)
    policy = load(trust)
    require(isinstance(policy, dict) and set(policy) == {
        "commit", "version", "run_id", "attempt", "approval_id", "identities", "records_sha256"})
    for key, value in dict(commit=commit, version=version, run_id=run_id, attempt=attempt).items():
        require(same(policy[key], value))
    require(nonempty(policy["approval_id"]) and isinstance(policy["identities"], dict))
    require(set(policy["identities"]) == set(CHECKS) and all(map(nonempty, policy["identities"].values())))
    records = root / "final" / "signatures.json"
    evidence = root / "final" / "verification"
    snapshot(root/"final",folder=True)
    snapshot(evidence,folder=True)
    record_state = snapshot(records)
    require(records.stat().st_nlink == 1)
    rows = load(records)
    require(digest(records) == policy["records_sha256"] and snapshot(records)==record_state)
    require(isinstance(rows, list) and len(rows) == 5)
    before = build_set(root, "internal", commit, version, run_id, attempt)
    after = build_set(root, "final", commit, version, run_id, attempt)
    # Detached signatures on Linux can cover identical bytes. Signing the
    # installers themselves on macOS and Windows must change their contents.
    require(before.keys() == after.keys())
    require({r["artifact_id"] for r in before.values()}.isdisjoint(
            {r["artifact_id"] for r in after.values()}))
    for stage, items in (("internal", before), ("final", after)):
        for row in items.values():
            require((root / stage / "installers" / row["name"]).stat().st_nlink == 1)
    logs = {}
    for row in rows:
        require(isinstance(row, dict))
        require(set(row) == {"input", "output", "approval_id", "identity", "checks", "log_sha256"})
        result = row["output"]
        require(isinstance(result, dict) and nonempty(result.get("name")) and nonempty(result.get("target")))
        suffix = Path(result["name"]).suffix
        pair = (result["target"], suffix)
        require(pair in after)
        for actual, expected in ((row["input"], before[pair]), (result, after.pop(pair))):
            require(isinstance(actual, dict) and actual.keys() == expected.keys())
            require(all(same(actual[k], v) for k, v in expected.items()))
        platform = PLATFORM[suffix]
        if platform != "linux":
            require(row["input"]["sha256"] != result["sha256"])
        require(row["approval_id"] == policy["approval_id"] and
                row["identity"] == policy["identities"][platform])
        checks = row["checks"]
        require(isinstance(checks, dict) and checks.keys() == set(CHECKS[platform]))
        require(all(v is True for v in checks.values()))
        fingerprint = row["log_sha256"]
        require(isinstance(fingerprint, str) and re.fullmatch("[a-f0-9]{64}", fingerprint))
        log = evidence / fingerprint
        group = "linux" if platform == "linux" else result["target"]
        if group in logs:
            require(group=="linux" and logs[group]==fingerprint)
        else:
            require(fingerprint not in logs.values())
            state = snapshot(log)
            require(log.stat().st_nlink == 1 and log.stat().st_size > 0 and
                    digest(log) == fingerprint and snapshot(log)==state)
            logs[group] = fingerprint
    require(not after)
    require(snapshot(trust)==trust_state and snapshot(records)==record_state)


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("root", type=Path)
    parser.add_argument("commit")
    parser.add_argument("version")
    parser.add_argument("run_id", type=int)
    parser.add_argument("attempt", type=int)
    parser.add_argument("--trust", type=Path)
    try:
        review(**vars(parser.parse_args(argv)))
    except (OSError, ValueError, RecursionError):
        print("Signing hand-off blocked. Keep artifacts internal.", file=sys.stderr)
        return 3
    print("Records match. Independent platform review required. Publication NOT authorized.")
    return 0


if __name__ == "__main__":
    sys.exit(main())
