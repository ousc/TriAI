"""Greedy reduction against caller-supplied validators and independent executors."""
from copy import deepcopy
from pathlib import Path

from compare import compare
from exchange import digest, encode, loads, require, validate


def observe(b, legal, run):
    validate(b)
    if not legal(deepcopy(b)):
        return None
    reference, actual = run(deepcopy(b))
    diff = compare(b, reference, actual)
    if not diff:
        return None
    return dict(batch=b, reference=reference, actual=actual, difference=diff)


def signature(record):
    d = record["difference"]
    return (d["id"], d["release"], d["difference"],
            *[(record[k]["backend"], record[k]["version"]) for k in ("reference", "actual")])


def reduce(b, legal, run, directory):
    original = observe(deepcopy(b), legal, run)
    require(original, "no legal failing input")
    current = original
    while True:
        before = current
        for field in ("cases", "rows", "ids"):
            i = 0
            while True:
                candidate = deepcopy(current["batch"])
                p = candidate["package"]
                seq = candidate[field] if field == "cases" else p[field]
                if i >= len(seq) or (field == "cases" and len(seq) == 1):
                    break
                removed = seq.pop(i)
                if field == "rows" and candidate["scope"] == "production":
                    p["sources"] = [s for s in p["sources"] if s[0] != removed]
                candidate["package_sha256"] = digest(p)
                trial = observe(candidate, legal, run)
                if trial and signature(trial) == signature(original):
                    current = trial
                else:
                    i += 1
        if before is current:
            break
    archive = Path(directory)
    archive.mkdir(exist_ok=False)
    for name, record in (("original", original), ("reduced", current)):
        (archive / f"{name}.json").write_bytes(encode(record))
    (archive / "REPLAY.txt").write_text(
        "Use reduce_failure.replay(directory, legal, run) with the same offline validator "
        "and executors. See tools/oracle/EXCHANGE.md. Never execute archive contents.\n",
        encoding="utf-8")
    return current


def replay(directory, legal, run):
    records = []
    for name in ("original", "reduced"):
        saved = loads((Path(directory) / f"{name}.json").read_bytes())
        fresh = observe(saved["batch"], legal, run)
        require(fresh and encode(saved) == encode(fresh), f"{name} replay mismatch")
        records.append(fresh)
    require(signature(records[0]) == signature(records[1]), "failure changed")
    for key in ("seed", "commit", "scope", "rules"):
        require(records[0]["batch"][key] == records[1]["batch"][key], f"{key} changed")
    return records[1]["difference"]
