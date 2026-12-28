"""Reconcile five final files with independently supplied offline review records."""
import argparse
import hashlib
from pathlib import Path
import re
import sys
import time

if __package__:
    from . import isolation
else:
    import isolation

from build_identity import load
from install import receipts
from sign import records
from verify_artifacts import digest

require = isolation.require
fields = isolation.fields


def tampered_digest(path, offset):
    """Hash the prescribed one-bit mutation in memory. Never modify the package."""
    require(type(offset) is int and 0 <= offset < path.stat().st_size)
    sha = hashlib.sha256()
    with path.open("rb") as stream:
        for chunk in iter(lambda: stream.read(1024 * 1024), b""):
            if 0 <= offset < len(chunk):
                chunk = chunk[:offset] + bytes([chunk[offset] ^ 1]) + chunk[offset + 1:]
            sha.update(chunk)
            offset -= len(chunk)
    require(offset < 0)
    return sha.hexdigest()


def log_path(logs, key):
    require(isinstance(key, str) and re.fullmatch("[0-9a-f]{64}", key))
    path = logs / key
    isolation.regular(path)
    require(digest(path) == key)
    return path


def rejection(logs, result, build, file, start, end):
    test = load(log_path(logs, result))
    fields(test, "artifact_id original_sha256 offset mutated_sha256 result diagnostic_sha256 checked_at")
    isolation.equal(test["artifact_id"], build["artifact_id"])
    require(test["original_sha256"] == build["sha256"])
    isolation.fresh(start, end, test["checked_at"])
    require(test["result"] == "tampering-rejected")
    require(test["mutated_sha256"] != build["sha256"] and
            tampered_digest(file, test["offset"]) == test["mutated_sha256"])
    log_path(logs, test["diagnostic_sha256"])


def check_install(folder, expected, build):
    key = build["target"] + Path(build["name"]).suffix
    host = folder / key
    isolation.directory(host)
    receipt = isolation.bound(host / "receipt.json", expected)
    isolation.equal(receipt["installer"]["size"], build["size"])
    preserved = receipt["preserved"]
    fields(preserved, "before_uninstall after_uninstall after_reinstall")
    require(all(v == receipt["host"]["workspace_sha256"] for v in preserved.values()))
    for step in receipts.STEPS:
        isolation.regular(host / (step + ".log"))
    return receipt["host"]["snapshot"]


def platform_checks(grouped, logs, identities):
    # Platform adapters validate system records from the independent host.
    # They neither load private keys nor invoke any signing application.
    from sign.macos import checks as macos
    from sign.windows import checks as windows
    from sign.linux import checks as linux

    for name, verifier in (("macos", macos), ("windows", windows), ("linux", linux)):
        items = grouped[name]
        reports, builds = [], []
        require(len(items) == (2 if name == "macos" else 1))
        for key, matched in items.items():
            report = load(log_path(logs, key))
            require(len(matched) == (2 if name == "linux" else 1))
            checked = verifier.verify(report, matched, identities[name])
            fields(checked, " ".join(records.CHECKS[name]))
            require(all(value is True for value in checked.values()))
            reports.append(report)
            builds.extend(matched)
        if name == "macos":
            macos.verify_pair(reports, builds, identities[name])


def review(root, policy, trust, isolation_policy, now):
    policies = (policy, trust, isolation_policy)
    before = [isolation.snapshot(path) for path in policies]
    control = isolation.external(root, policy)
    fields(control, "reviewer trust_sha256 isolation_sha256 review_sha256 issued_at expires_at")
    isolation.fresh(control["issued_at"], control["expires_at"], now)
    isolation.text(control["reviewer"])
    expected = isolation.audit(root, isolation_policy, now)
    require(digest(isolation_policy) == control["isolation_sha256"])
    signer = isolation.external(root, trust)
    require(digest(trust) == control["trust_sha256"])
    require(signer["approval_id"] == expected["approval_id"])
    require(control["reviewer"].casefold() != expected["reviewer"].casefold())
    records.review(root, expected["commit"], expected["version"], expected["run_id"],
                   expected["attempt"], trust)
    final = root / "final"
    inventory = load(final / "inventory.json")
    builds = {r["artifact_id"]: r for r in load(final / "builds.json")}
    signer_logs = {row["log_sha256"] for row in load(final / "signatures.json")}
    evidence = root / "review"
    logs, installs = evidence / "logs", evidence / "install"
    for folder in (evidence, logs, installs):
        isolation.directory(folder)
    summary = isolation.bound(evidence / "summary.json", control["review_sha256"])
    fields(summary, "reviewer environment signing_credentials inventory_sha256 rows")
    isolation.text(summary["environment"])
    require(summary["reviewer"] == control["reviewer"] and summary["signing_credentials"] is False)
    isolation.separate_environments(summary["environment"], expected["sign_environment"],
                                    expected["publish_environment"])
    require(summary["inventory_sha256"] == digest(final / "inventory.json"))
    require(isinstance(summary["rows"], list) and len(summary["rows"]) == 5)
    grouped = {name: {} for name in records.CHECKS}
    snapshots = set()
    for entry in summary["rows"]:
        fields(entry, "artifact_id sha256 verified_at platform_log tamper_log receipt_sha256")
        require(type(entry["artifact_id"]) is int)
        build = builds.pop(entry["artifact_id"])
        require(build["sha256"] == entry["sha256"])
        isolation.fresh(expected["issued_at"], control["issued_at"] + 1, entry["verified_at"])
        platform = records.PLATFORM[Path(build["name"]).suffix]
        require(entry["platform_log"] not in signer_logs)
        grouped[platform].setdefault(entry["platform_log"], []).append(build)
        rejection(logs, entry["tamper_log"], build, final / "installers" / build["name"],
                  expected["issued_at"], control["issued_at"] + 1)
        snapshot = check_install(installs, entry["receipt_sha256"], build)
        require(snapshot not in snapshots)
        snapshots.add(snapshot)
    require(not builds)
    require(receipts.check(inventory, installs) == 5)
    platform_checks(grouped, logs, signer["identities"])
    isolation.equal([isolation.snapshot(path) for path in policies], before)
    return 5


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("root", type=Path)
    for key in ("policy", "trust", "isolation-policy"):
        parser.add_argument("--" + key, type=Path)
    args = parser.parse_args(argv)
    try:
        require(all([args.policy, args.trust, args.isolation_policy]))
        review(**vars(args), now=int(time.time()))
    except (*isolation.BLOCKED, ImportError):
        print("Independent review blocked. Keep artifacts internal.", file=sys.stderr)
        return 3
    print("Five independent receipt sets match. No publication authorization.")
    return 0


if __name__ == "__main__":
    sys.exit(main())
