"""Verify four native bundles against independent workflow receipts. No execution."""
import argparse
from pathlib import Path
from locks import TARGETS, static, require, load, digest
from verify_artifacts import check_commit


def verify(root, receipts, commit, version, stage, run_id, attempt):
    check_commit(commit)
    require(isinstance(version, str) and version.strip() and stage in ("internal", "final")
            and all(type(i) is int and i > 0 for i in (run_id, attempt)), "bad expected run")
    require(not root.is_symlink() and root.is_dir()
            and {p.name for p in root.iterdir()} == set(TARGETS), "four native targets required")
    require(isinstance(receipts, list) and len(receipts) == len(TARGETS), "expected four build records")
    remaining = set(TARGETS)
    artifact_ids = set()
    lock = None
    for row in receipts:
        require(isinstance(row, dict) and isinstance(row.get("target"), str)
                and row["target"] in remaining, "unknown or duplicate target")
        target = row["target"]
        remaining.remove(target)
        artifact = row.get("artifact_id")
        require(type(artifact) is int and artifact > 0 and artifact not in artifact_ids,
                "missing or reused artifact ID")
        artifact_ids.add(artifact)
        manifest = static(root / target, target)
        if lock is None:
            lock = manifest["cargo_lock"]
        require(lock == manifest["cargo_lock"], "mixed runner locks")
        expected = dict(target=target, commit=commit, version=version, stage=stage,
                        run_id=run_id, attempt=attempt, artifact_id=artifact,
                        sha256=manifest["sha256"], manifest_sha256=digest(root / target / "manifest.json"))
        require(all(type(row.get(k)) is int for k in ("run_id", "attempt")) and row == expected,
                "wrong build or manifest for " + target)
    return len(artifact_ids)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("root", type=Path)
    parser.add_argument("records", type=Path)
    parser.add_argument("commit")
    parser.add_argument("version")
    parser.add_argument("stage", choices=["internal", "final"])
    parser.add_argument("run_id", type=int)
    parser.add_argument("attempt", type=int)
    args = vars(parser.parse_args())
    print(verify(receipts=load(args.pop("records")), **args), "native bundles match")
