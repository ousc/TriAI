"""VA1 reference reducer. Evidence validation belongs to the independent runner."""
import json
import sys

ROWS = dict(A=3, B=3, C=3, D=4, E=3, F=2, G=2)
IDS = [f"{g}{r}.{n}" for g, rows in ROWS.items()
       for r in range(1, rows + 1) for n in range(1, 6)]
GATES = {"input", "isolation", "negatives", "consistency", "offline", "budget"}


def require(condition, msg):
    if not condition:
        raise ValueError(msg)


def unique(pairs):
    obj = {}
    for key, val in pairs:
        require(key not in obj, f"duplicate: {key}")
        obj[key] = val
    return obj


def nonempty(s):
    return isinstance(s, str) and bool(s.strip())


def score(report):
    require(isinstance(report, dict) and report.get("schema") == "VA1", "schema")
    require(report.get("mode") in ("zero", "assisted") and nonempty(report.get("run")), "mode/run")
    for name, keys in (("checks", set(IDS)), ("gates", GATES)):
        group = report.get(name)
        require(isinstance(group, dict) and set(group) == keys, name + " ids")
        for key, item in group.items():
            require(isinstance(item, dict) and nonempty(item.get("reason")), key + " reason")
            refs = item.get("evidence")
            require(isinstance(refs, list) and refs and all(map(nonempty, refs)), key + " evidence")
            require(item.get("status") in ("pass", "fail", "unknown", "skip", "error"), key + " status")
    checks = report["checks"]
    missed = {k: checks[k]["status"] for k in IDS if checks[k]["status"] != "pass"}
    failed = {k for k, v in report["gates"].items() if v["status"] != "pass"}
    if any(v in ("skip", "error") for v in missed.values()):
        failed.add("input")
    if any(k.startswith(("G1.", "G2.4", "G2.5")) for k in missed):
        failed.add("consistency")
    if any(k.startswith("G2.") for k in missed):
        failed.add("offline")
    for k in IDS:
        if not k.startswith("F"):
            continue
        outcome = checks[k].get("negative")
        require(outcome in ("rejected", "unresolved", "confirmed", "not_run"), k + " negative")
        if outcome in ("confirmed", "not_run"):
            failed.add("negatives")
            require(k in missed, k + " inconsistent pass")
        if outcome == "not_run":
            failed.add("input")
    points = {g: sum(k.startswith(g) and k not in missed for k in IDS) for g in ROWS}
    total = sum(points.values())
    return dict(schema="VA1", run=report["run"], mode=report["mode"], points=points,
                total=total, failed_gates=sorted(failed), missed=missed,
                qualified=total >= 90 and not failed)


if __name__ == "__main__":
    try:
        require(len(sys.argv) == 2, "usage: varray_score.py report.json")
        with open(sys.argv[1], encoding="utf-8") as stream:
            result = score(json.load(stream, object_pairs_hook=unique))
    except (OSError, ValueError) as exc:
        print(exc, file=sys.stderr)
        sys.exit(2)
    print(json.dumps(result, sort_keys=True))
    sys.exit(0 if result["qualified"] else 1)
