"""Independent scheduling, version and clock checks for the path service driver."""
from concurrent.futures import ThreadPoolExecutor
import io
import json
import os
from pathlib import Path
from tempfile import TemporaryDirectory
from threading import Event
import time
from types import SimpleNamespace
import unittest
from unittest.mock import patch

from dataset import build
from report import trace
from run import Scenario, annotate, frame


def jobs(count=3):
    return [dict(id=f"warm/{i}/0", at_us=100000*i, case="warm", session=0,
                 kind="query", release=0, deadline_us=2000000) for i in range(count)]


def driver(root, tasks):
    (root / "fingerprints").write_text('["a","b"]')
    answers = {j["id"]: ([20000,"incoming","direct"], [0]) for j in tasks}
    scenario = Scenario(SimpleNamespace(dataset=root, output=root),
                        dict(name="warm", sessions=1), root, answers)
    scenario.ready.set()
    return scenario


def page(key, revision=0, cursor=None):
    witness = "a" if revision == 0 else "b"
    return {"result": dict(workspace=key, release=str(revision), next_cursor=cursor,
                           items=[dict(caller="0", callee="20000",
                                       honey_id=f"{revision}:{witness}:0:20000")])}


class ClockTests(unittest.TestCase):
    def setUp(self):
        directory = TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.scenario = driver(Path(directory.name), jobs())

    def test_blocked_first_round_does_not_move_the_second_submission(self):
        scenario = self.scenario
        entered, resume = Event(), Event()
        clock = [0]
        sent = []

        def wait_until(at):
            if at:
                self.assertTrue(entered.wait(timeout=5))
            clock[0] = at

        def slow(args):
            sent.append(args["workspace"])
            if len(sent) == 1:
                entered.set()
                if not resume.wait(timeout=5):
                    raise TimeoutError("blocked")
                return page(args["workspace"])
            return dict(error="BUSY")

        class Lane:
            def submit(self, fn, job, row, ready):
                future = pool.submit(fn, job, row, ready)
                if job["at_us"] == 200000:
                    # The first two deadlines have now passed. The third
                    # request still has 99,999 us left when the lane drains.
                    clock[0] = 2100001
                    resume.set()
                return future

        scenario.wait_until = wait_until
        scenario.now = lambda: clock[0]
        scenario.ipc = slow
        with ThreadPoolExecutor(1) as pool:
            rows = scenario.dispatch(jobs(), [Lane()], None)
        self.assertEqual([r["start_us"] for r in rows], [0, 100000, 200000])
        self.assertEqual([r["queue_depth"] for r in rows], [0, 0, 1])
        self.assertEqual([r["queue_us"] for r in rows], [0, 2000001, 1900001])
        self.assertEqual([r["status"] for r in rows], ["timeout","timeout","rate_limited"])
        self.assertEqual(rows[0]["late_status"], "ok")
        self.assertEqual(rows[1]["reason"], "expired_in_queue")
        self.assertEqual(sent, ["warm/0/0", "warm/2/0"])
        self.assertEqual([r["id"] for r in rows], [j["id"] for j in jobs()])
        self.assertTrue(all("actual" not in r and "expected" not in r for r in rows))

    def test_stale_publish_cannot_mark_next_generation_ready(self):
        scenario = self.scenario
        scenario.wait_until = lambda _: None
        scenario.now = lambda: 0
        transitions = []
        class Control:
            def submit(self, fn, job, row, ready):
                from concurrent.futures import Future
                transitions.append(ready)
                if len(transitions) == 2:
                    transitions[0].set()
                result = Future()
                result.set_result(dict(row, status="ok", end_us=0))
                return result
        commands = [dict(kind="publish", id=f"p{i}", at_us=0, release=i) for i in (1, 2)]
        with ThreadPoolExecutor(1) as pool:
            rows = scenario.dispatch([*commands, dict(jobs()[0], release=2)], [pool], Control())
        self.assertEqual(rows[-1]["status"], "not_ready")
        self.assertNotIn("actual", rows[-1])
        self.assertFalse(scenario.ready.is_set())

    def test_control_write_error_and_query_retain_both_ids(self):
        scenario = self.scenario
        scenario.now = lambda: 0
        scenario.server = SimpleNamespace(stdin=io.BytesIO())
        scenario.server.stdin.close()
        command = dict(kind="publish", id="p1", at_us=0, release=1)
        with ThreadPoolExecutor(1) as pool, ThreadPoolExecutor(1) as control:
            rows = scenario.dispatch([command, dict(jobs()[0], release=1)], [pool], control)
        self.assertEqual([(r["id"], r["status"]) for r in rows],
                         [("p1","error"), ("warm/0/0","not_ready")])

    def test_page_and_proof_versions_survive_for_classification(self):
        scenario = self.scenario
        scenario.now = lambda: 0
        key = jobs()[0]["id"]
        with patch.object(scenario, "ipc", side_effect=[page(key, 0, "next"), page(key, 1)]):
            with ThreadPoolExecutor(1) as pool:
                row, = scenario.dispatch(jobs(1), [pool], None)
        self.assertEqual(row["observed"], [0, 1])
        self.assertEqual(row["pages"], 2)
        self.assertEqual(row["source_sha256"], ["a", "b"])

    def test_page_times_and_memory_respect_each_window(self):
        rows = [dict(id="a", status="ok", queue_us=5, start_us=10, end_us=30, pages=2),
                dict(id="b", status="timeout", queue_us=1, start_us=32, end_us=34)]
        samples = [(0,100), (15,200), (31,900), (35,2000)]
        annotate(rows, samples, {"a": [(1500,2300), (1500,2700)]})
        self.assertEqual([rows[0][k] for k in ("scan_us","solve_us","transfer_us")], [3,5,7])
        self.assertEqual([r["rss_bytes"] for r in rows], [200,900])
        self.assertNotIn("solve_us", rows[1])
        with self.assertRaisesRegex(ValueError, "missing page timer"):
            annotate(rows, samples, {"a":[(1,1)]})
        with self.assertRaisesRegex(ValueError, "stage times"):
            annotate(rows, samples, {"a":[(10000,10000)]*2})

    def test_truncated_frames_are_not_answers(self):
        class Truncated(io.BytesIO):
            def write(self, data):
                return len(data)
        for data in [b"\0", (10).to_bytes(4, "big") + b"{}"]:
            with self.assertRaisesRegex(ValueError, "truncated"):
                frame(Truncated(data), {})


@unittest.skipUnless(os.environ.get("TRIAI_BENCH_PATHS"), "requires bench_paths executable")
class RealClockTests(unittest.TestCase):
    def test_stalled_request_and_raw_event_files(self):
        with TemporaryDirectory() as directory:
            root = Path(directory)
            build(root / "data")
            endpoint = root / "endpoint"
            endpoint.mkdir(mode=0o700)
            args = SimpleNamespace(dataset=root / "data", output=root,
                                   server=Path(os.environ["TRIAI_BENCH_PATHS"]).resolve())
            tasks = [j for j in trace() if j["case"] == "warm"][:12]
            answers = {key: (params, expected) for key, params, expected in
                       map(json.loads, (args.dataset / "answers").read_bytes().splitlines())}
            scenario = Scenario(args, dict(name="warm", sessions=1), endpoint, answers)
            send = scenario.ipc

            def slow(args):
                answer = send(args)
                if args["workspace"] == "warm/0/0":
                    time.sleep(2.15)
                return answer

            with patch.object(scenario,"ipc",slow), patch("run.trace",return_value=tasks):
                rows = scenario.collect()
            logged = [json.loads(line) for line in scenario.audit.read_bytes().splitlines()]
            self.assertEqual(logged, rows)
            self.assertEqual([r["id"] for r in logged], [j["id"] for j in tasks])
            self.assertEqual(rows[0]["status"], "timeout")
            self.assertLess(rows[1]["start_us"], rows[0]["end_us"])
            self.assertGreater(rows[1]["queue_us"], 0)
            self.assertTrue(all(r["start_us"] >= r["at_us"] for r in rows))
            self.assertTrue(any(r["status"] == "ok" for r in rows[2:]))
            for row in rows:
                if row["status"] == "ok":
                    self.assertEqual(set(map(int, row["actual"])), set(answers[row["id"]][1]))
                    self.assertEqual(row["observed"], [0])
                else:
                    self.assertEqual(row["status"], "timeout")
                    self.assertNotIn("actual", row)
            self.assertGreater(max(r["rss_bytes"] for r in rows), 0)
