"""Linux component benchmark: pre-resolved call edges, daemon IPC and real MCP clients."""
import argparse
from concurrent.futures import ThreadPoolExecutor
from collections import defaultdict
import json
import os
from pathlib import Path
import platform
import select
import socket
import subprocess
import tempfile
from threading import Event, Lock, Thread
import time

from dataset import digest, encode, oracle
from report import MANIFEST, report, require, trace, trace_id


def read_line(process):
    if not select.select([process.stdout], [], [], 30)[0]:
        raise TimeoutError("process stalled")
    line = process.stdout.readline()
    require(line, "unexpected process exit")
    return json.loads(line)


def frame(stream, data):
    encoded = encode(data)
    stream.write(len(encoded).to_bytes(4, "big") + encoded)
    stream.flush()
    header = stream.read(4)
    require(len(header) == 4, "truncated local header")
    size = int.from_bytes(header, "big")
    require(0 < size <= 4194304, "invalid local frame")
    body = stream.read(size)
    require(len(body) == size, "truncated local frame")
    return json.loads(body)


def close(process):
    if process is None:
        return
    process.stdin.close()
    try:
        process.wait(timeout=3)
    except subprocess.TimeoutExpired:
        process.kill()
        process.wait()
    process.stdout.close()


def annotate(rows, samples, timers):
    """Attach only the page clocks for this request and the RSS in its window."""
    from bisect import bisect_right
    require(samples and all(a[0] <= b[0] for a, b in zip(samples, samples[1:])),
            "missing or unordered memory samples")
    seen = set()
    for row in rows:
        key = row["id"]
        require(key not in seen, "duplicate terminal event")
        seen.add(key)
        if "queue_us" not in row:
            continue
        a = max(0, bisect_right(samples, (row["start_us"], float("inf"))) - 1)
        b = bisect_right(samples, (row["end_us"], float("inf")))
        row["rss_bytes"] = max(x[1] for x in samples[a:max(a + 1, b)])
        if row["status"] != "ok":
            continue
        pages = timers.get(key, [])
        require(len(pages) == row["pages"] > 0, "missing page timer")
        require(all(type(t) is int and t >= 0 for page in pages for t in page), "invalid timer")
        scan, solve = (sum(column) // 1000 for column in zip(*pages))
        transfer = row["end_us"] - row["start_us"] - row["queue_us"] - scan - solve
        require(transfer >= 0, "inconsistent stage times")
        row.update(scan_us=scan, solve_us=solve, transfer_us=transfer)


class Peer:
    def __init__(self, binary, directory):
        self.seq = 0
        self.process = subprocess.Popen([binary, "mcp"], stdin=subprocess.PIPE,
            stdout=subprocess.PIPE, env=dict(os.environ, TRIAI_STORE=str(directory)))
        try:
            result = self.rpc("initialize", dict(protocolVersion="2025-06-18", capabilities={},
                clientInfo=dict(name="bench", version="1")))
            require("tools" in result["capabilities"], "no MCP tools")
            self.send(dict(method="notifications/initialized"))
        except BaseException:
            close(self.process)
            raise

    def send(self, message):
        self.process.stdin.write(encode(dict(message,jsonrpc="2.0")))
        self.process.stdin.flush()

    def rpc(self, method, params):
        self.seq += 1
        self.send(dict(id=self.seq,method=method,params=params))
        reply = read_line(self.process)
        require(reply["id"] == self.seq, "MCP id")
        return reply["result"]

    def call(self, args):
        response = self.rpc("tools/call", dict(name="triai_calls",arguments=args))
        if response.get("isError"):
            return dict(error=response["content"][0]["text"])
        return dict(result=response["structuredContent"])


class Scenario:
    def __init__(self, args, case, root, answers):
        self.args, self.case, self.root, self.answers = args, case, root, answers
        self.server = None
        self.peers = []
        self.ready = Event()
        self.stop = Event()
        self.depth = 0
        self.lock = Lock()
        self.samples = []
        self.keys = json.loads((args.dataset/"fingerprints").read_bytes())
        self.timing = args.output / (case["name"] + ".timings")
        self.audit = args.output / (case["name"] + ".events")
        self.origin = time.monotonic_ns()

    def now(self):
        return (time.monotonic_ns()-self.origin)//1000

    def wait_until(self, scheduled):
        while (remaining := scheduled - self.now()) > 0:
            time.sleep(remaining / 1e6)

    def dispatch(self, jobs, workers, control):
        """Submit against one origin. Reads, writes and probes run off this clock."""
        pending = {}
        for job in jobs:
            key = job["id"]
            require(key not in pending, "duplicate scheduled job")
            self.wait_until(job["at_us"])
            row = dict(id=key, at_us=job["at_us"], release=job["release"])
            if job["kind"] == "query":
                with self.lock:
                    row.update(start_us=self.now(), queue_depth=self.depth,
                               deadline_at_us=job["at_us"] + job["deadline_us"])
                    self.depth += 1
                pending[key] = workers[job["session"]].submit(self.query, job, row, self.ready)
            else:
                # Each generation owns a different latch. Finishing an older
                # publication cannot make a later generation appear ready.
                self.ready = Event()
                row.update(start_us=self.now())
                pending[key] = control.submit(self.transition, job, row, self.ready)
        rows = []
        for key, future in pending.items():
            row = future.result()
            require(row["id"] == key and row.get("status") and "end_us" in row,
                    "mismatched terminal event")
            rows.append(row)
        return rows

    def start(self):
        with self.timing.open("ab") as log:
            self.server = subprocess.Popen([self.args.server,self.args.dataset,self.root,self.case["name"]],
                stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=log)
        require(read_line(self.server)==0, "server did not initialize")

    def ipc(self, args):
        with socket.socket(socket.AF_UNIX) as sock:
            sock.settimeout(5)
            sock.connect(str(self.root/".triai-ipc"/"local.sock"))
            with sock.makefile("rwb") as stream:
                hello = dict(protocol=1,max_frame=4194304)
                require(frame(stream, hello) == hello, "wrong handshake")
                key = args["workspace"]
                reply = frame(stream, dict(id=key,op="calls",args=args))
                require(reply.get("id") == key, "wrong response id")
                return reply

    def probe(self, rev):
        result = self.ipc(dict(workspace="probe",release=str(rev),target="1",symbol="20000",
                               direction="incoming",scope="direct",limit=100))["result"]
        expected = oracle(dict(file=0,release=rev,query="reverse_lookup"))
        require(int(result["release"])==rev and
                [int(v["caller"]) for v in result["items"]]==expected, "readiness probe mismatch")
        require(result["items"][0]["honey_id"].split(":")[:2]==[str(rev),self.keys[rev]],"wrong source")
        return result

    def sample(self):
        # Resident pages for all worker processes, including each MCP peer.
        while True:
            rss=0
            for proc in [self.server]+[p.process for p in self.peers]:
                try:
                    rss += int(Path(f"/proc/{proc.pid}/statm").read_text().split()[1])
                except (FileNotFoundError,ProcessLookupError,IndexError):
                    continue
            self.samples.append((self.now(),rss*os.sysconf("SC_PAGE_SIZE")))
            if self.stop.wait(.005):
                break

    def transition(self, job, row, ready):
        try:
            row["dispatch_us"] = self.now()
            if job["kind"]=="restart":
                close(self.server)
                self.start()
            else:
                self.server.stdin.write(encode(job["release"]))
                self.server.stdin.flush()
                require(read_line(self.server)==job["release"],"publish failed")
            self.probe(job["release"])
            row.update(status="ok",ready_release=job["release"],ready_probe="query_and_release")
            ready.set()
        except TimeoutError as exc:
            row.update(status="timeout",reason=str(exc))
        except Exception as exc:
            row.update(status="error",reason=str(exc))
        row.update(end_us=self.now())
        return row

    def query(self, job, row, ready):
        with self.lock:
            self.depth -= 1
            dispatch = self.now()
        row.update(dispatch_us=dispatch,queue_us=dispatch-row["start_us"],pages=0)
        deadline = job["at_us"]+job["deadline_us"]
        try:
            if dispatch >= deadline:
                row.update(status="timeout", reason="expired_in_queue")
                return row
            if not ready.is_set():
                row.update(status="not_ready")
                return row
            (symbol,direction,scope), expected = self.answers[job["id"]]
            args=dict(workspace=job["id"],release=str(job["release"]),target="1",
                      symbol=str(symbol),direction=direction,scope=scope,limit=100)
            call=self.peers[job["session"]].call if self.peers else self.ipc
            observed, actual, sources = [],[],set()
            cursors = set()
            while self.now() < deadline:
                if not row["pages"]:
                    row["sent_us"] = self.now()
                reply=call(args)
                row["received_us"] = self.now()
                if "error" in reply:
                    error=reply["error"]
                    row.update(status={"BUSY":"rate_limited","TIMEOUT":"timeout",
                        "INDEX_NOT_READY":"not_ready","FORBIDDEN":"rejected"}.get(error,"error"),
                        reason=error)
                    return row
                page=reply["result"]
                require(page.get("workspace") == job["id"], "wrong workspace")
                row["pages"]+=1
                observed.append(int(page["release"]))
                for item in page["items"]:
                    origin,source,caller,callee=item["honey_id"].split(":")
                    require(0 <= int(origin) < len(self.keys) and source == self.keys[int(origin)],
                            "wrong snapshot digest")
                    observed.append(int(origin))
                    sources.add(source)
                    endpoint="caller" if direction=="incoming" else "callee"
                    actual.append(item[endpoint])
                    require((caller,callee)==(item["caller"],item["callee"]),"wrong edge witness")
                if page["next_cursor"] is None:
                    row.update(status="ok",actual=actual,expected=list(map(str,expected)),
                               observed=sorted(set(observed)),source_sha256=sorted(sources))
                    return row
                cursor = page["next_cursor"]
                require(isinstance(cursor, str) and cursor and cursor not in cursors, "repeated cursor")
                cursors.add(cursor)
                args["cursor"]=cursor
            row.update(status="timeout")
        except TimeoutError:
            row.update(status="timeout")
        except Exception as exc:
            row.update(status="error",reason=str(exc))
        finally:
            row["end_us"]=self.now()
            if row["end_us"]>deadline and row["status"] != "timeout":
                row.update(late_status=row["status"],status="timeout")
                for key in ["observed","actual","expected","source_sha256"]:
                    row.pop(key,None)
        return row

    def run(self):
        self.start()
        self.probe(0)
        name=self.case["name"]
        if name=="agents":
            for _ in range(self.case["sessions"]):
                self.peers.append(Peer(self.args.cli,self.root))
        if name=="churn":
            args=dict(workspace="old",release="0",target="1",symbol="30000",
                      direction="outgoing",scope="direct",limit=100)
            args["cursor"]=self.ipc(args)["result"]["next_cursor"]
        self.ready.set()
        workers=[ThreadPoolExecutor(1) for _ in range(self.case["sessions"])]
        control=ThreadPoolExecutor(1)
        self.origin=time.monotonic_ns()
        sampler=Thread(target=self.sample,daemon=True)
        sampler.start()
        try:
            records = self.dispatch((j for j in trace() if j["case"] == name), workers, control)
        finally:
            control.shutdown()
            for pool in workers:
                pool.shutdown()
            self.stop.set()
            sampler.join()
        if name=="churn":
            page=self.ipc(args)["result"]
            require(page["release"]=="0" and [int(x["callee"]) for x in page["items"]]==list(range(100,200))
                    and all(x["honey_id"].split(":")[1]==self.keys[0] for x in page["items"]),"old cursor")
            before=self.probe(10)
            self.server.stdin.write(encode(11))
            self.server.stdin.flush()
            require(read_line(self.server)==11, "source refresh failed")
            after=self.probe(11)
            require(before["items"][0]["caller"]==after["items"][0]["caller"] and
                    self.keys[10]!=self.keys[11],"source-only mutation")
            (self.args.output/"retention.json").write_bytes(encode([page,before,after]))
        return records

    def collect(self):
        try:
            rows=self.run()
        finally:
            for peer in self.peers:
                close(peer.process)
            close(self.server)
        times=defaultdict(list)
        for line in self.timing.read_bytes().splitlines():
            key,scan,solve=json.loads(line)
            times[key].append((scan,solve))
        annotate(rows,self.samples,times)
        self.audit.write_bytes(b"".join(map(encode,rows)))
        (self.args.output/(self.case["name"]+".rss")).write_bytes(encode(self.samples))
        return rows


def main():
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument("dataset",type=Path)
    parser.add_argument("output",type=Path)
    parser.add_argument("--commit",required=True)
    parser.add_argument("--server",type=Path,default=Path("target/release/examples/bench_paths"))
    parser.add_argument("--cli",type=Path,default=Path("target/release/triai"))
    args=parser.parse_args()
    fingerprint=digest(args.dataset)
    require(fingerprint==(args.dataset/"sha256").read_text(),"changed dataset")
    answers={key:(params,expected) for key,params,expected in
             map(json.loads,(args.dataset/"answers").read_bytes().splitlines())}
    args.output.mkdir()
    header=dict(format="triai-run/1",source="measured",machine=platform.node(),
        os=platform.platform(),cpu=platform.processor() or platform.machine(),
        ram_bytes=os.sysconf("SC_PHYS_PAGES")*os.sysconf("SC_PAGE_SIZE"),
        commit=args.commit,dataset_sha256=fingerprint,trace_sha256=trace_id(),
        executor="paths-ipc/1",scope="pre-resolved edges, IPC, agents via MCP",
        initial_releases={c["name"]:0 for c in MANIFEST["scenarios"]})
    rows=[header]
    with (args.output/"observations.jsonl").open("xb") as out:
        out.write(encode(header))
        for case in MANIFEST["scenarios"]:
            with tempfile.TemporaryDirectory() as temp:
                records=Scenario(args,case,Path(temp),answers).collect()
            rows.extend(records)
            out.writelines(map(encode,records))
            out.flush()
    (args.output/"report.json").write_bytes(encode(report(rows,measured_only=True)))


if __name__=="__main__":
    main()
