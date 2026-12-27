"""Match one installer directory to records from one trusted workflow attempt."""
import argparse
import json
from pathlib import Path

from verify_artifacts import snapshot, unique_object, verify


def load(path):
    before = snapshot(path)
    if before[2] > 65536:
        raise ValueError("expected small regular JSON file")
    value = json.loads(path.read_text(encoding="utf-8"), object_pairs_hook=unique_object)
    if snapshot(path) != before:
        raise ValueError("record changed during verification")
    return value


def check(root, stage, commit, version, run_id, attempt):
    if stage not in ("internal", "final") or any(type(x) is not int or x <= 0 for x in (run_id, attempt)):
        raise ValueError("invalid stage or build identity")
    folder = root / stage
    snapshot(root,folder=True)
    snapshot(folder,folder=True)
    return verify_bound(folder/"inventory.json", folder/"installers", folder/"builds.json",
                        stage, commit, version, run_id, attempt)


def verify_bound(manifest, directory, records, stage, commit, version, run_id, attempt):
    before = snapshot(records)
    rows = verify(manifest, directory, commit, version)
    result = bind(rows, load(records), stage, run_id, attempt)
    if snapshot(records) != before:
        raise ValueError("build records changed during verification")
    return result


def bind(rows, records, stage, run_id, attempt):
    if stage not in ("internal", "final") or any(type(x) is not int or x <= 0 for x in (run_id, attempt)):
        raise ValueError("invalid stage or build identity")
    inventory = {r["name"]: r for r in rows}
    if not isinstance(records, list) or len(records) != 5:
        raise ValueError("expected five build records")
    ids = set()
    for record in records:
        if not isinstance(record, dict) or not isinstance(record.get("name"), str):
            raise ValueError("invalid build record")
        row = inventory.pop(record["name"], None)
        artifact = record.get("artifact_id")
        if type(artifact) is not int or artifact <= 0 or artifact in ids:
            raise ValueError("invalid or repeated artifact ID")
        ids.add(artifact)
        if (row is None or type(record.get("attempt")) is not int or type(record.get("run_id")) is not int
                or type(record.get("size")) is not int
                or record != dict(row, run_id=run_id, attempt=attempt, artifact_id=artifact, stage=stage)):
            raise ValueError(f"build identity mismatch for {record['name']!r}")
    return len(ids)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("root", type=Path)
    parser.add_argument("stage", choices=["internal", "final"])
    parser.add_argument("commit")
    parser.add_argument("version")
    parser.add_argument("run_id", type=int)
    parser.add_argument("attempt", type=int)
    print(check(**vars(parser.parse_args())), "artifacts match. Signatures NOT checked.")
