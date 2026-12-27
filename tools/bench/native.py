"""Linux x86_64 production daemon benchmark. Separate from the fixed path-kernel trace."""
import argparse
import base64
from collections import Counter
from concurrent.futures import ThreadPoolExecutor
from contextlib import ExitStack
import hashlib
import json
import os
from pathlib import Path
import platform
import re
import select
import socket
import subprocess
import tempfile
from threading import Event, Lock, Thread
import time

from dataset import encode
from report import MANIFEST, require, tails
from run import Peer, close, frame

WORKSPACE = "native-bench"
PERIOD = MANIFEST["period_us"]
LIMIT = MANIFEST["deadline_us"]


def compact(obj):
    # The service authenticates serde_json::to_vec(Package), in field order.
    return json.dumps(obj, separators=(",", ":")).encode()


def sha(data):
    return hashlib.sha256(data).hexdigest()


def package(release):
    """A single source call site with two independent choices of declaration."""
    decl = {"a": 258, "b": 260}[release]
    rows = sorted([
        ["targetUnit", [256, 256]], ["validTarget", [256]], ["memberOf", [256, 256]],
        ["buildPath", [256, 256, 256]], ["fileIn", [256, 256, 256, 256]],
        ["byteSize", [256, 4]], ["rangeAt", [256, 256, 0, 1]],
        ["rangeAt", [decl, 256, 2, 3]], ["lexical", [256, 256, 1]],
        ["lexical", [decl, 256, 0]], ["spelling", [256, 257, 256]],
        ["spelling", [decl, 257, 256]], ["completeScope", [256, 256]],
        ["staticMethod", [decl]], ["calleeName", [256, 256]],
        ["tokenRole", [256, 3]], ["enclosing", [256, 259]],
    ])
    return dict(schema="triai/1", release=release, parent=None,
                ids=[0, 1, 2, 3, 4, 256, 257, 258, 259, 260], rows=rows,
                dictionary=[[i, "symbol", f'["{i}"]'] for i in range(256, 261)],
                objects=[[256, base64.b64encode(f"f {release}!".encode()).decode()]],
                sources=[[row, 256, 0, 4, "bench/1"] for row in rows], approvals=[])


def cases(release):
    # Oracle and requests are computed without traversing the rows.
    decl = {"a": "258", "b": "260"}[release]
    common = dict(workspace=WORKSPACE, release=release)
    result = []
    for direction, scope in [("outgoing", "direct"), ("incoming", "direct"),
                             ("outgoing", "reachable")]:
        args = dict(common, target="256", symbol="259" if direction == "outgoing" else decl,
                    direction=direction, scope=scope, limit=100)
        direct = scope == "direct"
        handle = sha(compact([WORKSPACE, release, "R18" if direct else "R19",
                              [256, 256 if direct else 259, int(decl)]]))
        item = dict(caller="259", callee=decl, honey_id=handle)
        if direct:
            item["site"] = "256"
        result.append(["calls", args, dict(common, items=[item], coverage="unknown", next_cursor=None)])
    text = f'["{decl}"]'
    item = dict(entity=decl, kind="symbol", label=text, score=1.0, source="exact")
    result.append(["search", dict(common, text=text, mode="exact", limit=1),
                   dict(common, items=[item], coverage="partial", next_cursor=None)])
    return result


def schedule(rounds):
    for release, phase, width in [("a", "warm", 1), ("a", "concurrent", 8),
                                  ("a", "agents", 20), ("a", "reopened", 1), ("b", "control", 1)]:
        for tick in range(rounds):
            for lane in range(width):
                yield dict(id=f"{phase}/{tick}/{lane}", phase=phase, session=lane,
                           release=release, at_us=tick * PERIOD, deadline_us=LIMIT,
                           case=(tick + lane) % 4)


def dataset(rounds):
    return dict(format="triai-native-input/1", packages={r: package(r) for r in "ab"},
                cases={r: cases(r) for r in "ab"}, trace=list(schedule(rounds)))


def ipc(root, rid, op, args):
    with socket.socket(socket.AF_UNIX) as sock:
        sock.settimeout(32)
        sock.connect(str(root / ".triai-ipc" / "local.sock"))
        with sock.makefile("rwb") as stream:
            hello = dict(protocol=1, max_frame=4194304)
            require(frame(stream, hello) == hello, "protocol mismatch")
            response = frame(stream, dict(id=rid, op=op, args=args))
            require(response.get("id") == rid, "request mismatch")
            return response


def probe(root, cli, release, out, label):
    op, args, expected = cases(release)[0]
    require(ipc(root, "probe", op, args)["result"] == expected, "wrong native call")
    subject = dict(relation="R18", args=["256", "256", expected["items"][0]["callee"]])
    replay = ipc(root, "proof", "explain", dict(workspace=WORKSPACE, release=release,
                 subject=subject, view="replay"))["result"]
    body = replay["result"]
    require(replay["release"] == release and body["next_cursor"] is None and
            body["honey_id"] == expected["items"][0]["honey_id"], "wrong evidence")
    path = out / f"{label}.honey"
    path.write_bytes(base64.b64decode(body["bytes_base64"], validate=True))
    checked = subprocess.check_output([cli, "offline", "replay", path], timeout=30)
    require(checked.strip() == b"true", "offline replay disagrees")
    return sha(path.read_bytes())


def stop_server(process):
    if process.poll() is None:
        process.terminate()
        try:
            process.wait(timeout=5)
        except subprocess.TimeoutExpired:
            process.kill()
            process.wait()
    process.stdout.close()


def launch(stack, binaries, root, release, out, label):
    start = time.monotonic_ns()
    with (out / "service.log").open("ab") as log:
        server = subprocess.Popen([binaries / "triai-daemon"], stdout=subprocess.PIPE,
            stdin=subprocess.DEVNULL, stderr=log, start_new_session=True,
            env=dict(os.environ, TRIAI_STORE=str(root), TRIAI_WORKSPACE=WORKSPACE))
    stack.callback(stop_server, server)
    require(select.select([server.stdout], [], [], 60)[0] and
            server.stdout.readline().strip() == b"READY", "startup failed, see service.log")
    proof = probe(root, binaries / "triai", release, out, label)
    with (out / "readiness.jsonl").open("ab") as log:
        log.write(encode(dict(phase=label, release=release, proof_sha256=proof,
                              ready_and_replayed_us=(time.monotonic_ns() - start) // 1000)))
    return server


def memory(group, peers, now, stop, samples):
    # The daemon owns a new process group inherited by its short-lived readers.
    page = os.sysconf("SC_PAGE_SIZE")
    while True:
        resident = 0
        for stat in Path("/proc").glob("[0-9]*/stat"):
            try:
                fields = stat.read_bytes().rsplit(b") ", 1)[1].split()
                if int(fields[2]) == group or int(stat.parent.name) in peers:
                    resident += int(fields[21]) * page
            except (OSError, IndexError, ValueError):
                continue
        samples.append((now(), resident))
        if stop.wait(.005):
            break


def phase(args, server, root, tasks, queries):
    name = tasks[0]["phase"]
    width = 1 + max(j["session"] for j in tasks)
    lock = Lock()
    waiting = 0
    samples = []
    stop = Event()
    peers = []
    with ExitStack() as stack:
        if name == "agents":
            for _ in range(width):
                client = Peer(args.bin / "triai", root)
                stack.callback(close, client.process)
                peers.append(client)
        lanes = [stack.enter_context(ThreadPoolExecutor(1)) for _ in range(width)]
        origin = time.monotonic_ns()

        def now():
            return (time.monotonic_ns() - origin) // 1000

        def request(job, row):
            nonlocal waiting
            with lock:
                waiting -= 1
            when = now()
            row.update(queue_us=when - row["start_us"], dispatch_us=when)
            cutoff = job["at_us"] + job["deadline_us"]
            op, params, expected = queries[job["case"]]
            try:
                if args.delay_ms and job["at_us"] == 0:
                    time.sleep(args.delay_ms / 1000)
                if now() >= cutoff:
                    row.update(status="timeout", reason="expired_before_send")
                    return row
                row["sent_us"] = now()
                if peers:
                    client = peers[job["session"]]
                    msg = client.rpc("tools/call", dict(name="triai_" + op, arguments=params))
                    reply = (dict(error=msg["content"][0]["text"]) if msg.get("isError")
                             else dict(result=msg["structuredContent"]))
                else:
                    reply = ipc(root, job["id"], op, params)
                row.update(reply=reply, received_us=now())
                if "error" in reply:
                    code = reply["error"]
                    row.update(status={"BUSY": "rate_limited", "TIMEOUT": "timeout",
                        "INDEX_NOT_READY": "not_ready", "FORBIDDEN": "rejected"}.get(code, "error"),
                        reason=code)
                else:
                    value = reply["result"]
                    row.update(status="ok", wrong_version=value.get("release") != job["release"],
                               wrong_answer=value != expected)
            except TimeoutError:
                row.update(status="timeout", reason="transport_timeout")
            except Exception as exc:
                row.update(status="error", reason=repr(exc))
            finally:
                row["end_us"] = now()
                if row["end_us"] > cutoff:
                    row.update(late_status=row["status"], status="timeout")
            return row

        sampler = Thread(target=memory, args=(server.pid, {p.process.pid for p in peers},
                                             now, stop, samples), daemon=True)
        sampler.start()
        futures = []
        try:
            for job in tasks:
                while now() < job["at_us"]:
                    time.sleep(max(0, job["at_us"] - now()) / 1e6)
                with lock:
                    waiting += 1
                    row = dict(id=job["id"], start_us=now(), queue_depth=waiting)
                futures.append(lanes[job["session"]].submit(request, job, row))
            rows = [future.result() for future in futures]
        finally:
            stop.set()
            sampler.join()
        require(samples and max(v for _, v in samples) > 0, "missing process memory samples")
        (args.output / f"{name}.rss").write_bytes(b"".join(map(encode, samples)))
        return rows


def collect(args, data):
    for release in "ab":
        with tempfile.TemporaryDirectory(prefix="tri-native-") as directory:
            root = Path(directory).resolve()
            raw = compact(data["packages"][release])
            policy = dict(workspace=WORKSPACE, replay=True, approved={release: sha(raw)})
            for filename, content in [("initial.json", raw), ("policy.json", encode(policy))]:
                with (root / filename).open("xb") as f:
                    os.fchmod(f.fileno(), 0o600)
                    f.write(content)
            for phases in ([["warm", "concurrent", "agents"], ["reopened"]]
                           if release == "a" else [["control"]]):
                with ExitStack() as stack:
                    server = launch(stack, args.bin, root, release, args.output, phases[0])
                    for name in phases:
                        tasks = [j for j in data["trace"] if j["phase"] == name]
                        rows = phase(args, server, root, tasks, data["cases"][release])
                        with (args.output / "native.jsonl").open("ab") as out:
                            out.writelines(map(encode, rows))
                # A reopen must replay the persisted catalog without bootstrapping.
                (root / "initial.json").unlink(missing_ok=True)


def summarize(root):
    meta = json.loads((root / "metadata.json").read_bytes())
    data = dataset(meta["rounds"])
    raw = (root / "input.json").read_bytes()
    require(sha(raw) == meta["input_sha256"] and json.loads(raw) == data, "input mismatch")
    tasks = {j["id"]: j for j in data["trace"]}
    groups = {}
    for line in (root / "native.jsonl").read_bytes().splitlines():
        row = json.loads(line)
        job = tasks.pop(row["id"], None)
        require(job is not None, "duplicate or unknown job")
        require(job["at_us"] <= row["start_us"] <= row["dispatch_us"] <= row["end_us"]
                and row["queue_us"] == row["dispatch_us"] - row["start_us"]
                and row["queue_depth"] > 0, "invalid clock")
        if row["end_us"] > job["at_us"] + job["deadline_us"]:
            require(row["status"] == "timeout", "late success")
        require(row["status"] in {"ok","error","timeout","rejected","rate_limited","not_ready"},
                "invalid terminal status")
        value = row.get("reply", {}).get("result")
        if row["status"] == "ok":
            require(value is not None, "empty successful reply")
        if value is not None:
            expected = data["cases"][job["release"]][job["case"]][2]
            row["wrong_version"] = value["release"] != job["release"]
            row["wrong_answer"] = value != expected
        row["latency"] = row["end_us"] - job["at_us"]
        groups.setdefault(job["phase"], []).append(row)
    require(not tasks, "missing terminal events")
    result = {}
    for phase_name, rows in groups.items():
        samples = [json.loads(line) for line in (root / f"{phase_name}.rss").read_bytes().splitlines()]
        result[phase_name] = dict(
            tasks=len(rows), statuses=dict(Counter(r["status"] for r in rows)),
            disconnected=sum(r.get("reason") == "DISCONNECTED" for r in rows),
            errors=sum(r["status"] == "error" or r.get("late_status") == "error" for r in rows),
            replies=sum("result" in r.get("reply", {}) for r in rows),
            wrong_versions=sum(r.get("wrong_version", False) for r in rows),
            wrong_answers=sum(r.get("wrong_answer", False) for r in rows),
            queue_us=tails(r["queue_us"] for r in rows),
            max_queue_depth=max(r["queue_depth"] for r in rows),
            offered_to_terminal_us=tails(r["latency"] for r in rows),
            request_reply_us=tails(r["received_us"] - r["sent_us"] for r in rows if "received_us" in r),
            sampled_peak_rss_bytes=max(v for _, v in samples))
    ready = [json.loads(line) for line in (root / "readiness.jsonl").read_bytes().splitlines()]
    require([(r["phase"],r["release"]) for r in ready] ==
            [("warm","a"),("reopened","a"),("control","b")], "missing readiness record")
    for entry in ready:
        require(entry["proof_sha256"] == sha((root / (entry["phase"] + ".honey")).read_bytes()),
                "changed replay artifact")
    require(ready[0]["proof_sha256"] == ready[1]["proof_sha256"] != ready[2]["proof_sha256"],
            "reopen or control evidence mismatch")
    return dict(metadata=meta, readiness=ready, phases=result, thresholds=None)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("output", type=Path)
    parser.add_argument("--bin", type=Path, default=Path("target/release"))
    parser.add_argument("--commit")
    parser.add_argument("--rounds", type=int, default=MANIFEST["rounds"])
    parser.add_argument("--delay-ms", type=int, default=0, help="delay first task on every lane")
    parser.add_argument("--report", action="store_true", help="recheck saved artifacts only")
    args = parser.parse_args()
    if not args.report:
        require(platform.system() == "Linux" and platform.machine() == "x86_64", "Linux x86_64 only")
        require(re.fullmatch(r"[a-f0-9]{40}([a-f0-9]{24})?", args.commit or ""), "full commit required")
        require(4 <= args.rounds <= 10000 and 0 <= args.delay_ms <= 10000, "invalid timing")
        args.bin = args.bin.resolve()
        executables = ["triai", "triai-daemon", "triai-reader"]
        data = dataset(args.rounds)
        # Preserve Package field order for exact re-import and authorization.
        raw = compact(data)
        meta = dict(format="triai-native-run/1", commit=args.commit,
                    executables={n: sha((args.bin / n).read_bytes()) for n in executables},
                    executor_sha256={n: sha(Path(__file__).with_name(n).read_bytes())
                                     for n in ["native.py", "run.py", "dataset.py", "report.py", "workload.json"]},
                    machine=platform.node(), os=platform.platform(), cpus=os.cpu_count(),
                    ram_bytes=os.sysconf("SC_PHYS_PAGES") * os.sysconf("SC_PAGE_SIZE"),
                    rounds=args.rounds, delay_ms=args.delay_ms, input_sha256=sha(raw))
        args.output.mkdir()
        (args.output / "metadata.json").write_bytes(encode(meta))
        (args.output / "input.json").write_bytes(raw)
        collect(args, data)
    summary = summarize(args.output)
    print(json.dumps(summary, indent=2))
    if any(g["wrong_answers"] or g["wrong_versions"] or g["errors"] or g["disconnected"]
           or not g["statuses"].get("ok")
           for g in summary["phases"].values()):
        raise SystemExit("request error, wrong answer, wrong release or no successful request in a phase")


if __name__ == "__main__":
    main()
