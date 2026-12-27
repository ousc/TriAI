"""Emit a deterministic workload or summarize external observations. No timers here."""
import argparse
from collections import Counter, defaultdict
import hashlib
import json
from pathlib import Path
import re
import sys
import unittest

ROOT = Path(__file__).resolve().parent
MANIFEST = json.loads((ROOT / "workload.json").read_text(encoding="utf-8"))
STATUSES = ("ok", "rejected", "rate_limited", "timeout", "not_ready", "error")
OUTCOMES = STATUSES + ("mixed_version", "wrong_version", "wrong_answer")
STAGES = ("scan_us", "transfer_us", "solve_us")


def require(condition, message):
    if not condition:
        raise ValueError(message)


def trace():
    """Independent scenario clocks. Round barriers specify offered work, not completion."""
    files = MANIFEST["files"]
    shapes = MANIFEST["queries"]
    for case in MANIFEST["scenarios"]:
        name = case["name"]
        revision = 0
        for tick in range(MANIFEST["rounds"]):
            at = tick * MANIFEST["period_us"]
            if "change_every" in case and tick % case["change_every"] == 0:
                count = case["changed_files"]
                start = (revision * count) % files
                revision += 1
                yield dict(id=f"{name}/publish/{revision}", case=name, kind="publish",
                           at_us=at, release=revision, first_file=start, files=count)
            if tick == case.get("restart_round"):
                yield dict(id=f"{name}/restart", case=name, kind="restart",
                           at_us=at, release=revision)
            for client in range(case["sessions"]):
                shape = shapes[(tick + client) % len(shapes)]
                yield dict(id=f"{name}/{tick}/{client}", case=name, kind="query",
                           at_us=at, release=revision, session=client, query=shape["name"],
                           file=(tick * 97 + client * 31) % files,
                           deadline_us=MANIFEST["deadline_us"])


def trace_id():
    digest = hashlib.sha256()
    for item in (MANIFEST, *trace()):
        digest.update((json.dumps(item, sort_keys=True, separators=(",", ":")) + "\n").encode())
    return digest.hexdigest()


def percentile(values, pct):
    ordered = sorted(values)
    # Nearest rank. Empty cohorts have no latency instead of a fabricated zero.
    return ordered[(len(ordered) * pct - 1) // 100] if ordered else None


def tails(values):
    values = list(values)
    return {f"p{p}": percentile(values, p) for p in (95, 99)}


def number(row, key):
    n = row.get(key)
    require(type(n) is int and n >= 0, f"expected nonnegative integer {key}")
    return n


def ids(row, key):
    values = row.get(key)
    require(isinstance(values, list) and all(isinstance(v, str) and v for v in values),
            f"invalid {key}")
    return set(values)


def classify(job, row):
    """Use an independent oracle, not a self-reported correctness flag."""
    status = row["status"]
    if status != "ok":
        return status, False, False
    versions = row.get("observed")
    require(isinstance(versions, list) and versions and
            all(type(v) is int and v >= 0 for v in versions), "missing observed releases")
    expected, actual = ids(row, "expected"), ids(row, "actual")
    if len(set(versions)) != 1:
        outcome = "mixed_version"
    elif versions[0] != job["release"]:
        outcome = "wrong_version"
    elif expected != actual:
        outcome = "wrong_answer"
    else:
        outcome = "ok"
    return outcome, bool(expected - actual), bool(actual - expected)


def summarize(samples):
    samples = list(samples)
    counts = Counter(outcome for _, outcome, _, _ in samples)
    rows = [row for row, *_ in samples]
    ok = [row for row, outcome, *_ in samples if outcome == "ok"]
    elapsed = max((r["end_us"] for r in rows), default=0) - min(
        (r["start_us"] for r in rows), default=0)
    return {
        "requests": len(rows),
        "correct_completions": len(ok),
        "failed_requests": len(rows) - len(ok),
        "counts": {k: counts[k] for k in OUTCOMES},
        "rates": {k: counts[k] / len(rows) if rows else None for k in OUTCOMES},
        "failure_rate": (len(rows) - len(ok)) / len(rows) if rows else None,
        "false_negative_requests": sum(neg for _, _, neg, _ in samples),
        "false_positive_requests": sum(pos for _, _, _, pos in samples),
        "checked_answers": sum(r["status"] == "ok" for r in rows),
        "successful_qps": len(ok) * 1_000_000 / elapsed if elapsed else None,
        "success_latency_us": tails(r["end_us"] - r["start_us"] for r in ok),
        "all_latency_us": tails(r["end_us"] - r["start_us"] for r in rows),
        "queue_us": tails(r["queue_us"] for r in rows),
        "peak_queue_depth": max((r["queue_depth"] for r in rows), default=None),
        "peak_rss_bytes": max((r["rss_bytes"] for r in rows), default=None),
        "stages": {k: tails(r[k] for r in ok) for k in STAGES},
    }


def readiness(jobs):
    counts = Counter(row["status"] for row in jobs)
    return {
        "attempts": len(jobs),
        "counts": {k: counts[k] for k in STATUSES},
        "unready": len(jobs) - counts["ok"],
        "unready_rate": (len(jobs) - counts["ok"]) / len(jobs) if jobs else None,
        "ready_latency_us": tails(r["end_us"] - r["start_us"] for r in jobs
                                  if r["status"] == "ok"),
    }


def report(records, *, measured_only=False):
    records = iter(records)
    header = next(records, None)
    require(isinstance(header, dict) and header.get("format") == "triai-run/1", "invalid run")
    require(header.get("source") in ("measured", "fixture"), "missing source")
    measured = header["source"] == "measured"
    require(not measured_only or measured, "fixture cannot count as measurement")
    for key in ("machine", "commit", "dataset_sha256", "trace_sha256"):
        require(isinstance(header.get(key), str) and header[key].strip(), f"missing {key}")
    require(re.fullmatch(r"[0-9a-f]{40}([0-9a-f]{24})?", header["commit"]), "invalid commit")
    require(re.fullmatch(r"[0-9a-f]{64}", header["dataset_sha256"]), "invalid dataset hash")
    require(header["trace_sha256"] == trace_id(), "different workload")
    if measured:
        require(header["commit"].strip("0") and header["machine"] != "fixture", "fixture identity")
        for key in ("os", "cpu", "executor"):
            require(isinstance(header.get(key), str) and header[key].strip(), f"missing {key}")
        require(number(header, "ram_bytes") > 0, "missing RAM")
        require(header.get("initial_releases") == {c["name"]: 0 for c in MANIFEST["scenarios"]}
                and all(type(x) is int for x in header["initial_releases"].values()), "initial releases")
    pending = {job["id"]: job for job in trace()}
    groups, by_query, transitions = defaultdict(list), defaultdict(list), defaultdict(list)
    for row in records:
        require(isinstance(row, dict) and isinstance(row.get("id"), str), "missing id")
        job = pending.pop(row["id"], None)
        require(job is not None, f"duplicate or unknown observation {row['id']}")
        require(row.get("status") in STATUSES, "unknown status")
        elapsed = number(row, "end_us") - number(row, "start_us")
        require(elapsed >= 0, "inverted timing")
        require(row["start_us"] >= job["at_us"], "early submission")
        if job["kind"] != "query":
            if row["status"] == "ok":
                require(number(row, "ready_release") == job["release"], "wrong ready release")
                if measured:
                    require(row.get("ready_probe") == "query_and_release", "missing ready probe")
            transitions[job["kind"]].append(row)
            continue
        require(number(row, "queue_us") <= elapsed, "invalid queue duration")
        number(row, "rss_bytes")
        number(row, "queue_depth")
        if row["status"] == "ok":
            require(row["end_us"] <= job["at_us"] + job["deadline_us"], "missed deadline")
            stages = sum(number(row, key) for key in STAGES)
            require(stages + row["queue_us"] <= elapsed, "overlapping stage accounting")
            if measured and header["executor"] == "paths-ipc/1":
                # A collector must not be able to make a wrong reply look right
                # by copying its own returned members into the expectation.
                from dataset import oracle
                require(ids(row, "expected") == set(map(str, oracle(job))), "incorrect path oracle")
        sample = (row, *classify(job, row))
        groups[job["case"]].append(sample)
        by_query[(job["case"], job["query"])].append(sample)
    if pending:
        raise ValueError(f"missing {len(pending)} observations, first {next(iter(pending))}")
    cases = {}
    for name, samples in groups.items():
        cases[name] = summarize(samples)
        cases[name]["queries"] = {q: summarize(v) for (c, q), v in by_query.items() if c == name}
    gates = {
        "measured": measured,
        "all_shapes_checked": all(q["checked_answers"] for c in cases.values()
                                  for q in c["queries"].values()),
        "zero_version_or_member_errors": all(not c["counts"][k] for c in cases.values()
            for k in ("mixed_version", "wrong_version", "wrong_answer")),
        "all_transitions_ready": all(r["status"] == "ok" for v in transitions.values() for r in v),
    }
    return {"run": header, "thresholds": None, "scenarios": cases,
            "review": {"gates": gates, "status": "awaiting_review" if all(gates.values())
                       else "incomplete", "product_accepted": False},
            "readiness": {k: readiness(v) for k, v in transitions.items()}}


def unique_fields(pairs):
    result = {}
    for key, value in pairs:
        require(key not in result, f"duplicate JSON field {key}")
        result[key] = value
    return result


def non_finite(token):
    raise ValueError(f"non-finite JSON number {token}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--measured-only", action="store_true")
    actions = parser.add_mutually_exclusive_group(required=True)
    actions.add_argument("--check", action="store_true")
    actions.add_argument("--trace", action="store_true")
    actions.add_argument("records", nargs="?", type=Path)
    args = parser.parse_args()
    if args.measured_only and not args.records:
        parser.error("--measured-only requires a run file")
    if args.check:
        suite = unittest.defaultTestLoader.discover(str(ROOT), "test_report.py")
        ok = unittest.TextTestRunner().run(suite).wasSuccessful()
        print("Fixture checks only. No performance measurements or regression thresholds.")
        return 0 if ok else 1
    if args.trace:
        print(json.dumps({"workload": MANIFEST, "trace_sha256": trace_id()}, sort_keys=True))
        for job in trace():
            print(json.dumps(job, sort_keys=True))
        return 0
    try:
        with args.records.open(encoding="utf-8") as f:
            result = report((json.loads(line, object_pairs_hook=unique_fields,
                                        parse_constant=non_finite) for line in f),
                            measured_only=args.measured_only)
    except (ValueError, OSError) as exc:
        print(f"invalid run: {exc}", file=sys.stderr)
        return 2
    print(json.dumps(result, indent=2, sort_keys=True))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
