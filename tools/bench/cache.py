"""Pair cold and warm path queries. Only forward/reverse adjacency is discarded."""
import argparse
from collections import defaultdict
from hashlib import sha256
import json
from pathlib import Path
import re
import tempfile
import time

from dataset import encode, oracle, request, verify
from report import MANIFEST, require, tails, trace, trace_id
from run import Scenario


class CacheScenario(Scenario):
    def start(self):
        self.pages = defaultdict(list)
        self.started_ns = time.monotonic_ns()
        super().start()

    def ipc(self, args):
        response = super().ipc(dict(args, bench_cache=True))
        if "result" in response:
            self.pages[args["workspace"]].append(response["result"])
        return response

    def probe(self, rev):
        result = super().probe(rev)
        self.primed_ns = time.monotonic_ns()
        return result

    def measurements(self):
        rows = self.collect()
        require(self.started_ns <= self.primed_ns <= self.origin, "preflight overlaps timed reads")
        name = self.case["name"]
        setup = dict(case=name, setup_ns=self.primed_ns-self.started_ns,
                     gap_before_clock_ns=self.origin-self.primed_ns, probe=self.pages.pop("probe"))
        (self.args.output / f"{name}.setup").write_bytes(encode(setup))
        with (self.args.output / f"{name}.cache").open("xb") as out:
            for row in rows:
                out.write(encode(dict(id=row["id"], pages=self.pages.pop(row["id"], []))))
        require(not self.pages, "unmatched page telemetry")


def check_event(event, mode, fingerprint, prime_ns):
    require(event.get("scope") == ["forward", "reverse"], "unknown cache scope")
    require(event.get("snapshot") == fingerprint, "wrong cached release")
    for name in ("lookup_ns", "solve_ns", "discard_ns"):
        require(type(event.get(name)) is int and event[name] >= 0, f"missing {name}")
    if mode == "cold":
        require(event.get("hit") is False and event.get("discarded") is True
                and event.get("prime_ns") is None, "unconfirmed cold reset")
    else:
        require(mode == "warm" and event.get("hit") is True and event.get("discarded") is False
                and event["discard_ns"] == 0 and type(prime_ns) is int
                and event.get("prime_ns") == prime_ns, "unconfirmed warm hit")


def check_setup(setup, mode, fingerprint):
    require(setup["case"] == mode and setup["gap_before_clock_ns"] >= 0, "invalid setup boundary")
    probe, = setup["probe"]
    require(probe["release"] == "0" and probe["workspace"] == "probe", "bad setup probe")
    event = probe["cache"]
    prime_ns = event["prime_ns"]
    check_event(event, mode, fingerprint, prime_ns)
    if prime_ns is not None:
        require(0 <= prime_ns <= setup["setup_ns"], "priming outside setup")
    return prime_ns


def check_query(job, row, pages, fingerprint, prime_ns):
    require(job["release"] == 0 and row["id"] == job["id"], "wrong job")
    require(row["status"] == "ok", "terminal " + row["status"])
    require(job["at_us"] <= row["start_us"] <= row["end_us"] <= job["at_us"]+job["deadline_us"],
            "invalid schedule")
    require(row["observed"] == [0] and row["source_sha256"] == [fingerprint], "wrong source")
    symbol, direction, _ = request(job)
    members = sorted(oracle(job))
    require(row["pages"] == len(pages) == (len(members)+99)//100, "missing cache events")
    require(list(map(int, row["actual"])) == members, "wrong members")
    witnesses = []
    scan_ns = solve_ns = discard_ns = 0
    for offset, page in enumerate(pages):
        require(page["release"] == "0" and page["workspace"] == job["id"], "foreign page")
        event = page["cache"]
        check_event(event, job["case"], fingerprint, prime_ns)
        scan_ns += event["lookup_ns"]
        discard_ns += event["discard_ns"]
        solve_ns += event["solve_ns"]
        expected = members[offset*100:(offset+1)*100]
        require(len(page["items"]) == len(expected), "truncated page")
        for member, item in zip(expected, page["items"]):
            x, y = (member, symbol) if direction == "incoming" else (symbol, member)
            require((item["caller"], item["callee"]) == (str(x), str(y))
                    and item["honey_id"] == f"0:{fingerprint}:{x}:{y}", "wrong witness")
            witnesses.append(item["honey_id"])
    elapsed = row["end_us"] - row["start_us"]
    require(row["scan_us"] == (scan_ns + discard_ns)//1000 and row["solve_us"] == solve_ns//1000
            and elapsed == sum(row[k] for k in ("queue_us","transfer_us","scan_us","solve_us")),
            "timer mismatch")
    return dict(id=job["id"], honey_sha256=sha256(encode(witnesses)).hexdigest(),
                pages=len(pages), elapsed_us=elapsed, queue_us=row["queue_us"],
                transfer_us=row["transfer_us"], scan_us=row["scan_us"],
                solve_us=row["solve_us"], discard_ns=discard_ns, lookup_ns=scan_ns)


def records(path):
    result = {}
    for line in path.read_bytes().splitlines():
        row = json.loads(line)
        require(row["id"] not in result, "duplicate observation")
        result[row["id"]] = row
    return result


def evaluate(root, fingerprint):
    paired = defaultdict(dict)
    setups = {}
    errors = {}
    for mode in ("cold", "warm"):
        jobs = [j for j in trace() if j["case"] == mode]
        rows = records(root / f"{mode}.events")
        events = records(root / f"{mode}.cache")
        require(set(rows) == set(events) == {j["id"] for j in jobs}, "incomplete observations")
        setup = json.loads((root / f"{mode}.setup").read_bytes())
        prime = check_setup(setup, mode, fingerprint)
        setups[mode] = dict(setup_ns=setup["setup_ns"], prime_ns=prime,
                            gap_before_clock_ns=setup["gap_before_clock_ns"])
        for job in jobs:
            key = job["id"]
            try:
                result = check_query(job, rows[key], events[key]["pages"], fingerprint, prime)
            except (KeyError, ValueError, TypeError) as exc:
                errors[key] = str(exc)
                continue
            paired[(job["at_us"], job["query"], job["file"])][mode] = result
    complete = []
    for (at, shape, file), modes in paired.items():
        if modes.keys() != {"cold", "warm"}:
            continue
        require(modes["cold"]["honey_sha256"] == modes["warm"]["honey_sha256"], "unpaired honey")
        complete.append(dict(at_us=at, query=shape, file=file, **modes))
    summary = {}
    for shape in MANIFEST["queries"]:
        name = shape["name"]
        group = [p for p in complete if p["query"] == name]
        item = dict(pairs=len(group))
        for mode in ("cold", "warm"):
            item[mode] = {field: tails(pair[mode][field] for pair in group)
                          for field in ("elapsed_us","queue_us","scan_us","transfer_us",
                                        "solve_us","lookup_ns","discard_ns")}
            item[mode]["hits" if mode == "warm" else "resets"] = sum(p[mode]["pages"] for p in group)
        summary[name] = item
    return dict(setup=setups, shapes=summary, errors=errors, pairs=complete,
                complete=not errors and len(complete) == MANIFEST["rounds"])


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("dataset", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--commit")
    parser.add_argument("--server", type=Path, default=Path("target/release/examples/bench_paths"))
    parser.add_argument("--report", action="store_true", help="recheck a saved pair of runs")
    args = parser.parse_args()
    data = verify(args.dataset)
    fingerprint = json.loads((args.dataset / "fingerprints").read_bytes())[0]
    meta_path = args.output / "cache-meta.json"
    if not args.report:
        require(re.fullmatch(r"[0-9a-f]{40}([0-9a-f]{24})?", args.commit or ""), "full commit required")
        args.output.mkdir()
        meta = dict(commit=args.commit, trace_sha256=trace_id(), snapshot=fingerprint,
                    dataset_sha256=data["sha256"], server_sha256=sha256(args.server.read_bytes()).hexdigest())
        meta_path.write_bytes(encode(meta))
        answers = {key: (params, expected) for key, params, expected in
                   map(json.loads, (args.dataset / "answers").read_bytes().splitlines())}
        for case in MANIFEST["scenarios"]:
            if case["name"] in ("cold", "warm"):
                with tempfile.TemporaryDirectory() as directory:
                    CacheScenario(args,case,Path(directory),answers).measurements()
    meta = json.loads(meta_path.read_bytes())
    require(meta["snapshot"] == fingerprint and meta["trace_sha256"] == trace_id()
            and meta["dataset_sha256"] == data["sha256"], "dataset mismatch")
    result = evaluate(args.output, fingerprint)
    pairs = result.pop("pairs")
    if not args.report:
        (args.output / "pairs.jsonl").write_bytes(b"".join(map(encode,pairs)))
        (args.output / "cache-summary.json").write_bytes(encode(result))
    print(json.dumps(result, indent=2))
    if not result["complete"]:
        raise SystemExit("incomplete cold/warm pairing")


if __name__ == "__main__":
    main()
