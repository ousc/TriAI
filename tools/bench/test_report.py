"""Synthetic observations exercise accounting only. No engine runs here."""
from collections import Counter
import unittest

from report import MANIFEST, percentile, report, trace, trace_id

EXPECTED_TRACE = "6698e0fb853bec3338ae5efe3d2163ec4c615f32f954e6d1c1b1018b92ba2ad4"


def fixture():
    yield dict(format="triai-run/1", machine="fixture", commit="0" * 40, source="fixture",
               dataset_sha256="1" * 64, trace_sha256=EXPECTED_TRACE)
    for job in trace():
        row = dict(id=job["id"], status="ok", start_us=job["at_us"], end_us=job["at_us"] + 10)
        if job["kind"] == "query":
            row.update(queue_depth=1, rss_bytes=1024, queue_us=1, observed=[job["release"]],
                       expected=["a"], actual=["a"], scan_us=2, transfer_us=2, solve_us=3)
        else:
            row.update(ready_release=job["release"])
        yield row


class MetricTests(unittest.TestCase):
    def test_changed_parameters_invalidate_the_entire_run(self):
        from unittest.mock import patch
        rows = list(fixture())
        self.assertEqual(list(trace()), list(trace()))
        for target, key in [(MANIFEST, "rounds"), (MANIFEST, "deadline_us"),
                            (MANIFEST["queries"][0], "width")]:
            with patch.dict(target, {key: target[key]+1}):
                with self.assertRaisesRegex(ValueError, "different workload"):
                    report(rows)

    def test_observation_boundary(self):
        rows = list(fixture())
        with self.assertRaisesRegex(ValueError, "fixture"):
            report(rows, measured_only=True)
        rows[0]["source"] = "measured"
        with self.assertRaisesRegex(ValueError, "fixture identity"):
            report(rows)
        rows[0].update(commit="a"*40, machine="synthetic-host", os="fixture-os",
                       cpu="synthetic", executor="simulator", ram_bytes=1024,
                       initial_releases={c["name"]: 0 for c in MANIFEST["scenarios"]})
        with self.assertRaisesRegex(ValueError, "missing ready probe"):
            report(rows)
        for row in rows[1:]:
            if "ready_release" in row:
                row["ready_probe"] = "query_and_release"
        report(rows, measured_only=True)
        rows[2]["start_us"] -= 1
        with self.assertRaisesRegex(ValueError, "early submission"):
            report(rows)
        rows[2]["start_us"] += 1
        rows[1]["end_us"] = MANIFEST["deadline_us"] + 1
        with self.assertRaisesRegex(ValueError, "missed deadline"):
            report(rows)

    def test_locked_schedule(self):
        self.assertEqual(trace_id(), EXPECTED_TRACE)
        jobs = list(trace())
        self.assertEqual(len({job["id"] for job in jobs}), 4611)
        self.assertEqual(Counter(j["case"] for j in jobs if j["kind"] == "query"), {
            "cold": 100, "warm": 100, "concurrent": 800, "agents": 2000,
            "churn": 800, "recovery": 800,
        })
        for job in jobs:
            if job["kind"] == "publish":
                self.assertEqual(job["files"] * 100, MANIFEST["files"])
                self.assertLessEqual(job["first_file"] + job["files"], MANIFEST["files"])

    def test_nearest_rank(self):
        self.assertIsNone(percentile([], 95))
        self.assertEqual(percentile([33], 99), 33)
        self.assertEqual(percentile(range(100, 0, -1), 95), 95)
        self.assertEqual(percentile(range(100, 0, -1), 99), 99)

    def test_outcomes_and_readiness(self):
        rows = list(fixture())
        by_id = {r["id"]: r for r in rows[1:]}
        for i, status in enumerate(("rejected", "rate_limited", "timeout", "not_ready", "error")):
            by_id[f"cold/{i}/0"].update(status=status, end_us=i * MANIFEST["period_us"] + 500)
        by_id["cold/5/0"].update(observed=[0, 1])
        by_id["cold/6/0"].update(observed=[1])
        by_id["cold/7/0"].update(actual=[])
        by_id["cold/8/0"].update(actual=["a", "b"])
        by_id["churn/publish/1"].update(status="timeout")
        by_id["recovery/restart"].update(status="not_ready")
        summary = report(rows)
        self.assertIsNone(summary["thresholds"])
        self.assertEqual(summary["run"]["source"], "fixture")
        cold = summary["scenarios"]["cold"]
        self.assertEqual(cold["counts"], {
            "ok": 91, "rejected": 1, "rate_limited": 1, "timeout": 1, "not_ready": 1,
            "error": 1, "wrong_version": 1, "mixed_version": 1, "wrong_answer": 2,
        })
        self.assertEqual(cold["false_negative_requests"], 1)
        self.assertEqual(cold["false_positive_requests"], 1)
        self.assertEqual(cold["checked_answers"], 95)
        self.assertEqual(cold["failure_rate"], .09)
        self.assertEqual(cold["success_latency_us"]["p99"], 10)
        self.assertEqual(cold["all_latency_us"]["p99"], 500)
        self.assertEqual(summary["readiness"]["publish"]["unready"], 1)
        self.assertIsNone(summary["readiness"]["restart"]["ready_latency_us"]["p95"])

    def test_partial_and_duplicate_observations_fail_closed(self):
        rows = list(fixture())
        with self.assertRaisesRegex(ValueError, "missing 1"):
            report(rows[:-1])
        with self.assertRaisesRegex(ValueError, "duplicate"):
            report(rows + rows[1:2])
        rows[0]["trace_sha256"] = "0" * 64
        with self.assertRaisesRegex(ValueError, "different workload"):
            report(rows)

    def test_no_success_oracle_and_release_are_mandatory(self):
        rows = list(fixture())
        rows[1]["observed"] = []
        with self.assertRaisesRegex(ValueError, "observed"):
            report(rows)
        rows[1]["observed"] = [0]
        del rows[1]["expected"]
        with self.assertRaisesRegex(ValueError, "expected"):
            report(rows)
        rows[1]["expected"] = ["a"]
        next(r for r in rows[1:] if r["id"] == "churn/publish/1")["ready_release"] = 0
        with self.assertRaisesRegex(ValueError, "wrong ready release"):
            report(rows)


class AccountingTests(unittest.TestCase):
    def test_latency_denominator_and_readiness_are_independent(self):
        rows = list(fixture())
        cold = [r for r in rows[1:] if r["id"].startswith("cold/")]
        for i, row in enumerate(cold):
            row.update(end_us=row["start_us"] + 10 + i)
        # The final five failures extend the offered interval. Only the first
        # 95 replies contribute to the success distribution or throughput.
        for row, status in zip(cold[-5:], ["rate_limited"] * 3 + ["not_ready"] * 2):
            row.update(status=status)
        for row in rows[1:]:
            if row["id"] in ("churn/publish/2", "churn/publish/5"):
                row.update(status="not_ready")
        out = report([rows[0], *reversed(rows[1:])])
        group = out["scenarios"]["cold"]
        self.assertEqual(group["correct_completions"], 95)
        self.assertEqual(group["failed_requests"], 5)
        self.assertEqual(group["failure_rate"], .05)
        self.assertEqual(group["rates"]["rate_limited"], .03)
        self.assertEqual(group["rates"]["not_ready"], .02)
        self.assertEqual(group["all_latency_us"], {"p95": 104, "p99": 108})
        self.assertEqual(group["success_latency_us"], {"p95": 100, "p99": 104})
        self.assertAlmostEqual(group["successful_qps"], 95_000_000 / 9_900_109)
        self.assertEqual(out["readiness"]["publish"]["unready_rate"], .2)
        self.assertFalse(out["review"]["gates"]["all_transitions_ready"])
        self.assertEqual(sum(v["requests"] for v in group["queries"].values()), 100)

    def test_version_precedence_does_not_hide_membership_errors(self):
        rows = list(fixture())
        rows[1].update(observed=[1, 2], actual=["b"])
        rows[2].update(observed=[1, 1], actual=[])
        rows[3].update(observed=[0, 0], actual=["a", "a", "c"])
        rows[4].update(expected=["b", "a"], actual=["a", "b", "a"])
        out = report(rows)
        group = out["scenarios"]["cold"]
        self.assertEqual([group["counts"][key] for key in
                          ("mixed_version", "wrong_version", "wrong_answer")], [1, 1, 1])
        self.assertEqual(group["false_negative_requests"], 2)
        self.assertEqual(group["false_positive_requests"], 2)
        self.assertEqual(group["checked_answers"], 100)
        self.assertEqual(group["failed_requests"], 3)
        self.assertFalse(out["review"]["gates"]["zero_version_or_member_errors"])

    def test_empty_sample_and_instantaneous_success(self):
        from report import summarize, readiness
        empty = summarize([])
        self.assertIsNone(empty["failure_rate"])
        self.assertIsNone(empty["rates"]["not_ready"])
        self.assertIsNone(empty["peak_rss_bytes"])
        self.assertIsNone(readiness([])["unready_rate"])
        row = dict(start_us=8, end_us=8, status="ok", queue_us=0, queue_depth=1,
                   rss_bytes=100, scan_us=0, transfer_us=0, solve_us=0)
        instantaneous = summarize([(row, "ok", False, False)])
        self.assertIsNone(instantaneous["successful_qps"])
        self.assertEqual(instantaneous["success_latency_us"], {"p95": 0, "p99": 0})
        self.assertEqual(instantaneous["failure_rate"], 0)

    def test_invalid_stage_and_path_expectation(self):
        rows = list(fixture())
        rows[1]["solve_us"] = 6
        with self.assertRaisesRegex(ValueError, "stage accounting"):
            report(rows)
        rows[1].update(solve_us=3, expected=["forged"], actual=["forged"])
        rows[0].update(commit="a"*64, machine="synthetic-host", source="measured",
                       os="fixture-os", cpu="synthetic", executor="paths-ipc/1",
                       ram_bytes=1024, initial_releases={c["name"]: 0 for c in MANIFEST["scenarios"]})
        with self.assertRaisesRegex(ValueError, "incorrect path oracle"):
            report(rows)

    def test_invalid_run_cli_returns_two_without_a_partial_report(self):
        import json
        from pathlib import Path
        import subprocess
        import sys
        from tempfile import TemporaryDirectory
        header, first, *_ = fixture()
        prefix = json.dumps(header) + "\n"
        entry = json.dumps(first) + "\n"
        with TemporaryDirectory() as root:
            path = Path(root) / "bad.jsonl"
            for body, error in [(prefix + entry, "missing 4610"),
                                (prefix + entry * 2, "duplicate or unknown"),
                                (prefix + '{"id":"bad","id":"cold/0/0"}', "duplicate JSON field"),
                                (prefix + '{"end_us":NaN}', "non-finite")]:
                with self.subTest(error=error):
                    path.write_text(body, encoding="utf-8")
                    run = subprocess.run([sys.executable, "-B", Path(__file__).with_name("report.py"), path],
                                         capture_output=True, text=True, timeout=30)
                    self.assertEqual(run.returncode, 2, run.stderr)
                    self.assertEqual(run.stdout, "")
                    self.assertIn(error, run.stderr)


class BoundaryTests(unittest.TestCase):
    def test_every_request_timed_out_has_no_answers(self):
        rows = list(fixture())
        for row in rows[1:]:
            if "expected" in row:
                for field in ["expected", "actual", "observed"]:
                    del row[field]
                row["status"] = "timeout"
        result = report(rows)
        self.assertFalse(result["review"]["gates"]["all_shapes_checked"])
        for summary in result["scenarios"].values():
            self.assertEqual(summary["checked_answers"], 0)
            self.assertEqual(summary["failure_rate"], 1)
            self.assertEqual(summary["successful_qps"], 0)
            self.assertIsNone(summary["stages"]["solve_us"]["p95"])

    def test_no_success_and_zero_time(self):
        from report import summarize
        sample = dict(start_us=1, end_us=1, status="timeout", queue_us=0,
                      queue_depth=0, rss_bytes=1)
        result = summarize([(sample,"timeout",False,False)] * 3)
        self.assertIsNone(result["successful_qps"])
        self.assertIsNone(result["success_latency_us"]["p99"])
        self.assertEqual(result["failure_rate"],1)
        self.assertEqual(result["checked_answers"],0)
        self.assertEqual(percentile(range(1,22),95),20)
        self.assertEqual(percentile(range(1,22),99),21)

    def test_independent_answer_digest(self):
        from dataset import build, digest, oracle
        from pathlib import Path
        from tempfile import TemporaryDirectory
        with TemporaryDirectory() as tmp:
            a,b = Path(tmp)/"a",Path(tmp)/"b"
            fingerprint = build(a)
            self.assertEqual(fingerprint,build(b))
            self.assertEqual(len(list((a/"files").iterdir())),10000)
            import json
            for revision in range(1,11):
                self.assertEqual(len(json.loads((a/str(revision)).read_bytes())),100)
            for query, size in [("reverse_lookup",1),("wide_fanout",1000),
                                ("impact_batch",32),("deep_chain",256)]:
                job = dict(query=query,file=0,release=0)
                expected = oracle(job)
                self.assertEqual(len(set(expected)),size)
                if query != "deep_chain":
                    self.assertNotEqual(expected,oracle(dict(job,release=1)))
            data=(a/"answers").read_bytes().splitlines(keepends=True)
            first=json.loads(data[0])
            first[2][0]+=1
            data[0]=json.dumps(first).encode()+b"\n"
            (a/"answers").write_bytes(b"".join(data))
            self.assertNotEqual(fingerprint,digest(a))


if __name__ == "__main__":
    unittest.main()
