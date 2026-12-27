"""Offline checks of cold/warm accounting and witness ownership."""
import copy
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

from cache import check_query, check_setup, evaluate
from dataset import encode

SNAP = "a" * 64


def fixture(mode):
    cold = mode == "cold"
    job = dict(id=mode+"/0/0", file=0, case=mode, release=0, query="reverse_lookup",
               at_us=0, deadline_us=2000000)
    event = dict(scope=["forward","reverse"], hit=not cold, discarded=cold,
                 prime_ns=None if cold else 50000000, lookup_ns=2000,
                 discard_ns=1000 if cold else 0, solve_ns=4000, snapshot=SNAP)
    item = dict(caller="0", callee="20000", honey_id=f"0:{SNAP}:0:20000")
    page = dict(workspace=job["id"], release="0", cache=event, items=[item])
    row = dict(id=job["id"], observed=[0], source_sha256=[SNAP], status="ok",
               actual=["0"], pages=1, start_us=1, end_us=11 if cold else 10,
               queue_us=1, scan_us=3 if cold else 2, transfer_us=2, solve_us=4)
    return job, row, page


class CacheChecks(unittest.TestCase):
    def test_priming_is_separate_and_only_completed_cold_pages_count(self):
        for mode in ("cold","warm"):
            job, row, page = fixture(mode)
            setup = dict(case=mode, setup_ns=60000000, gap_before_clock_ns=40,
                         probe=[dict(page, workspace="probe")])
            prime = check_setup(setup, mode, SNAP)
            entry = check_query(job, row, [page], SNAP, prime)
            self.assertEqual(entry["elapsed_us"], 10 if mode == "cold" else 9)
            self.assertEqual(entry["scan_us"], 3 if mode == "cold" else 2)
            with self.assertRaisesRegex(ValueError, "boundary"):
                check_setup(dict(setup,gap_before_clock_ns=-1),mode,SNAP)
            if mode == "warm":
                with self.assertRaisesRegex(ValueError, "priming"):
                    check_setup(dict(setup,setup_ns=1),mode,SNAP)
            for override in [dict(hit=mode=="cold"), dict(discarded=mode=="warm"),
                             dict(scope=["forward"]), dict(snapshot="other")]:
                bad = copy.deepcopy(page)
                bad["cache"].update(override)
                with self.assertRaises(ValueError):
                    check_query(job, row, [bad], SNAP, prime)

    def test_changed_witness_and_missing_timer_fail_closed(self):
        job, row, page = fixture("cold")
        with self.assertRaisesRegex(ValueError, "timer mismatch"):
            check_query(job, dict(row,scan_us=2), [page], SNAP, None)
        with self.assertRaisesRegex(ValueError, "missing cache events"):
            check_query(job, row, [], SNAP, None)
        page["items"][0]["honey_id"] = "1:"+SNAP+":0:20000"
        with self.assertRaisesRegex(ValueError, "wrong witness"):
            check_query(job, row, [page], SNAP, None)

    def test_failed_reset_excludes_both_sides_of_a_pair(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            jobs = []
            for mode in ("cold","warm"):
                job, row, page = fixture(mode)
                jobs.append(job)
                setup = dict(case=mode, setup_ns=60000000, gap_before_clock_ns=40,
                             probe=[dict(page, workspace="probe")])
                (root / f"{mode}.setup").write_bytes(encode(setup))
                (root / f"{mode}.events").write_bytes(encode(row))
                (root / f"{mode}.cache").write_bytes(encode(dict(id=job["id"], pages=[page])))
            with patch("cache.trace", return_value=jobs), patch.dict("cache.MANIFEST", rounds=1):
                result = evaluate(root, SNAP)
                self.assertTrue(result["complete"])
                self.assertEqual(len(result["pairs"]),1)
                cold, _, bad = fixture("cold")
                bad["cache"]["discarded"] = False
                (root / "cold.cache").write_bytes(encode(dict(id=cold["id"], pages=[bad])))
                invalid = evaluate(root, SNAP)
                self.assertFalse(invalid["complete"])
                self.assertIn("cold/0/0", invalid["errors"])
                group = invalid["shapes"]["reverse_lookup"]
                self.assertEqual(group["pairs"], 0)
                self.assertEqual(group["cold"]["resets"], 0)
                self.assertEqual(group["warm"]["hits"], 0)
                self.assertIsNone(group["warm"]["elapsed_us"]["p95"])


if __name__ == "__main__":
    unittest.main()
