"""Replay benchmark files, including non-query revisions and patch boundaries."""
import json
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import patch

import dataset


class DatasetTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        directory = TemporaryDirectory()
        cls.addClassCleanup(directory.cleanup)
        cls.root = Path(directory.name) / "first"
        cls.fingerprint = dataset.build(cls.root)

    def test_rebuild_and_replay_without_generator_or_oracle(self):
        second = self.root.parent / "second"
        self.assertEqual(dataset.build(second), self.fingerprint)
        with patch.object(dataset, "oracle", side_effect=AssertionError), \
             patch.object(dataset, "source", side_effect=AssertionError):
            self.assertEqual(dataset.verify(second), dict(
                files=10000, answers=4600, snapshots=12, sha256=self.fingerprint))

    def test_shapes_and_every_changed_batch(self):
        # Derive the expected caller set directly from patch file edges.
        root = self.root
        files = [json.loads((root / "files" / str(i)).read_bytes()) for i in range(10000)]
        for rev in range(1, 12):
            patch_rows = json.loads((root / str(rev)).read_bytes())
            self.assertEqual(len(patch_rows), 100)
            first = (rev - 1) * 100 if rev <= 10 else 0
            self.assertEqual([item[0] for item in patch_rows], list(range(first, first + 100)))
            for index, edges, text in patch_rows:
                old = files[index]
                self.assertNotEqual(old[2], text)
                self.assertEqual(old[1] == edges, rev == 11)
                files[index] = [index, edges, text]
            for shape, file_id, width in [
                    ("reverse_lookup", first + 99, 1),
                    ("wide_fanout", 0, 1000),
                    ("impact_batch", first // 32, 32),
                    ("deep_chain", 38, 256)]:
                job = dict(query=shape, file=file_id, release=rev)
                answer = dataset.oracle(job)
                self.assertEqual(len(set(answer)), width)
                previous = dataset.oracle(dict(job, release=rev - 1))
                self.assertEqual(set(answer) == set(previous), rev == 11 or shape == "deep_chain")
            fanout = {y for _, edges, _ in files for x, y in edges if x == 30000}
            self.assertEqual(fanout, set(dataset.oracle(dict(query="wide_fanout", file=0, release=rev))))
            chain = {x: y for _, edges, _ in files for x, y in edges if x >= 40000}
            visited = []
            node = 40000 + 38 * 257
            while node in chain:
                node = chain[node]
                visited.append(node)
                self.assertLessEqual(len(visited), 256)
            self.assertEqual(visited, dataset.oracle(dict(query="deep_chain", file=38, release=rev)))
        # Revision 11 must not advance the first unchanged file at index 1000.
        for i in (999, 1000, 1099, 9999):
            self.assertEqual(dataset.oracle(dict(query="reverse_lookup", file=i, release=11)),
                             [files[i][1][0][0]])

    def test_rehashed_wrong_answer_is_still_detected(self):
        path = self.root / "answers"
        original = path.read_bytes()
        self.addCleanup(path.write_bytes, original)
        self.addCleanup((self.root / "sha256").write_text, self.fingerprint)
        first, rest = original.split(b"\n", 1)
        entry = json.loads(first)
        entry[2][0] += 1
        path.write_bytes(dataset.encode(entry) + rest)
        changed = dataset.digest(self.root)
        self.assertNotEqual(changed, self.fingerprint)
        (self.root / "sha256").write_text(changed)
        with self.assertRaisesRegex(ValueError, "wrong members cold/0/0"):
            dataset.verify(self.root)

    def test_reject_invalid_query_and_incompatible_workload(self):
        for changes in [dict(query="typo"), dict(file=-1), dict(file=10000),
                        dict(release=12), dict(release=True)]:
            job = dict(query="reverse_lookup", file=0, release=0)
            job.update(changes)
            with self.assertRaises(ValueError):
                dataset.oracle(job)
        with patch.dict(dataset.MANIFEST["queries"][1], {"width": 999}):
            with self.assertRaisesRegex(ValueError, "graph dimensions"):
                dataset.check_layout()
        with patch.dict(dataset.MANIFEST["scenarios"][4], {"changed_files": 99}):
            with self.assertRaisesRegex(ValueError, "patch schedule"):
                dataset.check_layout()


if __name__ == "__main__":
    unittest.main()
