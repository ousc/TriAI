"""Freeze differential inputs before executing the backend, then check again."""
import hashlib
import json
from pathlib import Path
import re
import sys

ROOT = Path(__file__).resolve().parents[2]


def snapshot(directory, commit, plan):
    if (not isinstance(commit, str) or len(commit) not in (40,64)
            or not re.fullmatch(r"[0-9a-f]+", commit) or not commit.strip("0")):
        raise ValueError("expected a full Git commit")
    cases = directory / "cases"
    answers = json.loads((cases / "expected.json").read_bytes())
    h = hashlib.sha256()
    h.update((cases / "expected.json").read_bytes())
    for key in sorted(answers):
        raw = (cases / "inputs" / (key + ".json")).read_bytes()
        batch = json.loads(raw)
        if batch["commit"] != commit or batch["rules"] != "triai/1":
            raise ValueError(f"{key}: wrong commit or rule version")
        if batch["package_sha256"] != answers[key]["package_sha256"]:
            raise ValueError(f"{key}: wrong package")
        h.update(hashlib.sha256(raw).digest())
    return dict(commit=commit, inputs=h.hexdigest(), count=len(answers),
                plan=hashlib.sha256(plan.read_bytes()).hexdigest())


if __name__ == "__main__":
    mode, name, sha = sys.argv[1:]
    directory = Path(name)
    state = snapshot(directory, sha, ROOT / "tools/rules/plan.json")
    path = directory / "fixed-inputs.json"
    if mode == "freeze":
        with path.open("x") as output:
            json.dump(state, output)
    elif mode != "verify" or state != json.loads(path.read_bytes()):
        raise SystemExit("Differential inputs changed during execution")
    print(json.dumps(state, sort_keys=True))
