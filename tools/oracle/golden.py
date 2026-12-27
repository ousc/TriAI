"""Collect the 14.03 corpus or compare independent reports over the same inputs."""
import argparse
from collections import defaultdict
from pathlib import Path
import tempfile

import exchange as ex
from compare import compare
from fixtures.fixed import fixed_cases, production_cases
from persistent import collect, invoke


def load(path):
    return ex.loads(path.read_bytes())


def save(path, value):
    with path.open("xb") as stream:
        stream.write(ex.encode(value))


def fixture_set(commit, enumerate_rows=True):
    batches = {}
    for make in (fixed_cases, production_cases):
        for b, truth in make(commit):
            atom = b["cases"][0]
            rid = atom["id"]
            if enumerate_rows:
                _, name, *args = atom["input"]
                b["cases"].append(dict(id=rid+"-all", op="select", release=atom["release"],
                                       input=[name, [None]*len(args)]))
            ex.require(rid not in batches, "repeated fixture")
            batches[rid] = b, truth
    ex.require(len(batches) == 174, "expected 170 core and four production cases")
    return batches


def check_answer(batch, truth, report):
    indexed = ex.index(batch, report)
    cases = batch["cases"]
    ex.require(len(indexed) == len(cases), "incomplete answer set")
    ask = indexed[cases[0]["id"]]
    expected = "member" if type(truth) is bool else "error"
    ex.require((ask["kind"], ask["value"]) == (expected, truth),
               f"wrong golden answer: {ask}, expected {truth}")
    if len(cases) == 2:
        listing = indexed[cases[1]["id"]]
        if expected == "error":
            ex.require((listing["kind"], listing["value"]) == ("error", truth),
                       "rejected package returned a result")
        else:
            ex.require(listing["kind"] == "rows", "no enumeration")
            ex.require((cases[0]["input"][2:] in listing["value"]) == truth,
                       "enumeration disagrees with golden membership")
            ex.require(compare(batch, report, report) is None, "bad order, binding or duplicate")


def core_reports(worker, batches, version):
    core = [b for b, _ in batches.values() if b["scope"] == "core"]
    with tempfile.TemporaryDirectory(prefix="triai-core-oracle-") as directory:
        imported = invoke(worker, directory, "core-import", [b["package"] for b in core])
        status = imported["status"]
        ex.require(set(status) == {b["package"]["release"] for b in core}, "missing import status")
        requests = [[c["id"], c["release"], c["op"], c["input"]] for b in core
                    for c in b["cases"] if status[c["release"]] is None]
        observed = invoke(worker, directory, "core-query", requests)
    answers = defaultdict(list)
    ex.require(len(observed) == len(requests), "physical scan missing")
    for request, result in zip(requests, observed):
        ex.require(request[:2] == result[:2], "unexpected scan identity")
        answers[request[1]].append(result)
    for b in core:
        release = b["package"]["release"]
        records = answers[release]
        if status[release] is not None:
            records = [[c["id"], release, "error", status[release], "validation", None]
                       for c in b["cases"]]
        rows, scans = [], []
        for cid, rev, kind, raw, route, checksum in records:
            if status[release] is None:
                ex.require(checksum == b["package_sha256"], "physical data differs")
            value = raw if kind == "error" else ex.loads(raw)
            rows.append(dict(id=cid, release=rev, kind=kind, value=value))
            scans.append(dict(id=cid, release=rev, route=route, package_sha256=checksum))
        report = dict(batch_sha256=ex.digest(b), backend="triai-store", version=version, answers=rows)
        yield release, report, dict(imported=dict(rules_sha256=imported["rules_sha256"],
                                             status=status[release]), scans=scans)


def collect_all(worker, output, commit, enumerate_rows):
    worker = worker.resolve(strict=True)
    batches = fixture_set(commit, enumerate_rows)
    output.mkdir()
    for part in ("inputs", "reports", "audit"):
        (output / part).mkdir()
    for name, (b, _) in batches.items():
        save(output / "inputs" / (name+".json"), b)
    version = None

    def record(name, report, audit):
        save(output / "reports" / (name+".json"), report)
        save(output / "audit" / (name+".json"), audit)
        check_answer(*batches[name], report)

    for name, (b, _) in batches.items():
        if b["scope"] == "production":
            report, audit = collect(worker, b)
            version = report["version"]
            record(name, report, audit)
    for name, report, audit in core_reports(worker, batches, version):
        record(name, report, audit)
    result = dict(commit=commit, backend=version, batches=len(batches),
                  queries=sum(len(b["cases"]) for b, _ in batches.values()),
                  enumeration=enumerate_rows)
    save(output / "collection.json", result)
    return result


def require_files(path, names):
    ex.require({p.name for p in path.iterdir()} == {n+".json" for n in names},
               f"incomplete or unexpected files: {path}")


def compare_all(output, rust, lean=None):
    run = load(output / "collection.json")
    ex.require(run["enumeration"], "membership-only collection cannot certify row order")
    batches = fixture_set(run["commit"])
    core = {name for name, (b, _) in batches.items() if b["scope"] == "core"}
    for path in (output / "inputs", output / "reports", output / "audit", rust):
        require_files(path, batches)
    if lean is not None:
        require_files(lean, core)
    versions = defaultdict(set)
    relations = defaultdict(dict)
    hashes = set()
    for name, (b, truth) in sorted(batches.items()):
        filename = name+".json"
        ex.require(ex.encode(load(output / "inputs" / filename)) == ex.encode(b), name+": changed input")
        audit = load(output / "audit" / filename)
        hashes.add(audit["imported"]["rules_sha256"])
        ex.require([x["id"] for x in audit["scans"]] == [c["id"] for c in b["cases"]],
                   name+": missing scan")
        for item in audit["scans"]:
            if type(truth) is bool:
                ex.require(item["package_sha256"] == b["package_sha256"]
                           and "Fact+Keyed" in item["route"], name+": physical scan")
            else:
                ex.require(item["route"] == "validation", name+": invalid package accepted")
        reports = {"triai-store": load(output / "reports" / filename), "rust-full": load(rust / filename)}
        if lean is not None and name in core:
            reports["lean"] = load(lean / filename)
        for label, report in reports.items():
            allowed = {"lean", "lean-core"} if label == "lean" else {label}
            ex.require(report["backend"] in allowed, name+": wrong backend")
            versions[label].add(report["version"])
            check_answer(b, truth, report)
            diff = compare(b, reports["triai-store"], report)
            ex.require(diff is None, f"{name}: {label}: {diff}")
        if name in core:
            rule, sign = name.split("-")
            relations[rule][sign] = dict(batch_sha256=ex.digest(b), package_sha256=b["package_sha256"],
                                         expected=truth, reports={k: ex.digest(v) for k,v in reports.items()})
    ex.require(len(hashes) == 1 and all(len(v) == 1 for v in versions.values()), "mixed builds")
    ex.require(versions["triai-store"] == {run["backend"]}, "unexpected native executable")
    ex.require(set(relations) == {f"R{i:02d}" for i in range(1,86)}
               and all(set(v) == {"positive","negative"} for v in relations.values()), "missing relation")
    return dict(commit=run["commit"], rules_sha256=hashes.pop(), differences=0,
                core_backends=sorted(versions), production_backends=["rust-full","triai-store"],
                versions={k: next(iter(v)) for k,v in versions.items()}, relations=relations)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="mode", required=True)
    collect_args = commands.add_parser("collect")
    collect_args.add_argument("worker", type=Path)
    collect_args.add_argument("output", type=Path)
    collect_args.add_argument("commit")
    collect_args.add_argument("--members-only", action="store_true")
    for mode in ("pair", "three"):
        cmd = commands.add_parser(mode)
        cmd.add_argument("output", type=Path)
        cmd.add_argument("rust", type=Path)
        if mode == "three":
            cmd.add_argument("lean", type=Path)
    options = parser.parse_args()
    if options.mode == "collect":
        status = collect_all(options.worker, options.output, options.commit, not options.members_only)
    else:
        status = compare_all(options.output, options.rust, getattr(options, "lean", None))
        save(options.output / (options.mode+".json"), status)
        status = dict(commit=status["commit"], relations=len(status["relations"]),
                      core_backends=status["core_backends"], differences=status["differences"])
    print(ex.encode(status).decode())
