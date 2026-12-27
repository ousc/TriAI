"""Offline checks of native trace generation and raw event accounting."""
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest

from native import compact, dataset, encode, sha, summarize


class NativeTests(unittest.TestCase):
    def test_deterministic_approved_payloads_and_distinct_oracles(self):
        data = dataset(4)
        digest = sha(compact(data))
        self.assertEqual(digest, sha(compact(dataset(4))))
        self.assertEqual(len(data["trace"]), 124)
        self.assertEqual(len({task["id"] for task in data["trace"]}), 124)
        for before, after in zip(data["cases"]["a"], data["cases"]["b"]):
            self.assertNotEqual(before[2]["items"], after[2]["items"])
        data["cases"]["a"][0][2]["items"][0]["callee"] = "260"
        self.assertNotEqual(digest, sha(compact(data)))

    def test_late_answer_and_duplicate_id(self):
        with TemporaryDirectory() as tmp:
            root = Path(tmp)
            data = dataset(4)
            raw = compact(data)
            (root / "input.json").write_bytes(raw)
            (root / "metadata.json").write_bytes(encode(dict(rounds=4, input_sha256=sha(raw))))
            rows = []
            for job in data["trace"]:
                t = job["at_us"]
                expected = data["cases"][job["release"]][job["case"]][2]
                rows.append(dict(id=job["id"], start_us=t, dispatch_us=t, end_us=t+10,
                                 queue_us=0, queue_depth=1, status="ok", reply=dict(result=expected)))
            rows[0].update(end_us=data["trace"][0]["deadline_us"]+1, status="timeout",
                           reply=dict(result=data["cases"]["b"][0][2]))
            for phase in {job["phase"] for job in data["trace"]}:
                (root / f"{phase}.rss").write_bytes(encode([0, 1]))
            with (root / "readiness.jsonl").open("wb") as log:
                for phase, release in [("warm","a"),("reopened","a"),("control","b")]:
                    (root / f"{phase}.honey").write_bytes(release.encode())
                    log.write(encode(dict(phase=phase,release=release,proof_sha256=sha(release.encode()))))
            events = root / "native.jsonl"
            events.write_bytes(b"".join(map(encode, rows)))
            warm = summarize(root)["phases"]["warm"]
            self.assertEqual(warm["statuses"], {"timeout": 1, "ok": 3})
            self.assertEqual((warm["wrong_answers"], warm["wrong_versions"]), (1, 1))
            with events.open("ab") as log:
                log.write(encode(rows[0]))
            with self.assertRaisesRegex(ValueError, "duplicate"):
                summarize(root)
