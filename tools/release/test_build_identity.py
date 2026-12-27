import json
import unittest
from unittest.mock import patch

import test_verify_artifacts as samples
from build_identity import check, verify


class BuildIdentity(unittest.TestCase):
    def setUp(self):
        self.sample = samples.Inventory()
        self.sample.setUp()
        self.addCleanup(self.sample.doCleanups)
        self.root = self.sample.bundle.parent
        folder = self.root / "internal"
        folder.mkdir()
        self.sample.bundle.rename(folder / "installers")
        self.sample.manifest.rename(folder / "inventory.json")
        self.builds = folder / "builds.json"
        self.rows = [dict(r, stage="internal", run_id=18, attempt=1, artifact_id=i+1)
                     for i, r in enumerate(self.sample.rows)]

    def verify(self, records):
        self.builds.write_text(json.dumps(records), encoding="utf-8")
        return check(self.root, "internal", self.sample.commit, self.sample.version, 18, 1)

    def test_complete_attempt(self):
        self.assertEqual(self.verify(self.rows[::-1]), 5)

    def test_swapped_builds_while_hashing_even_when_replacement_matches(self):
        def replace(*args):
            rows = verify(*args)
            self.builds.write_text(json.dumps(self.rows,indent=2),encoding="utf-8")
            return rows
        with patch("build_identity.verify",side_effect=replace):
            with self.assertRaisesRegex(ValueError,"build records changed"):
                self.verify([dict(row,attempt=2) for row in self.rows])

    def test_partial_extra_and_noninteger_artifact_ids(self):
        for records in (self.rows[:-1],self.rows+self.rows[:1],
                        [dict(self.rows[0],artifact_id=True),*self.rows[1:]],
                        [dict(self.rows[0],artifact_id=1.0),*self.rows[1:]]):
            with self.assertRaises(ValueError):
                self.verify(records)

    def test_sha256_build_preserves_the_full_object_id(self):
        oid = "a"*40+"b"*24
        self.sample.commit = oid
        (self.root/"internal"/"inventory.json").write_text(
            json.dumps([dict(row,commit=oid) for row in self.sample.rows]), encoding="utf-8")
        rows = [dict(row,commit=oid) for row in self.rows]
        self.assertEqual(self.verify(rows),5)
        rows[0]["commit"] = oid[:40]
        with self.assertRaisesRegex(ValueError, "identity mismatch"):
            self.verify(rows)

    def test_mixed_or_overwritten(self):
        for field, value in (("run_id", 19), ("attempt", 2), ("attempt", True),
                             ("name", self.rows[1]["name"]), ("artifact_id", 2),
                             ("target", self.rows[1]["target"]), ("stage", "final"),
                             ("sha256", "f"*64), ("version", "2.0.0"), ("commit", "e"*40)):
            with self.subTest(field=field), self.assertRaises(ValueError):
                self.verify([{**self.rows[0],field:value}, *self.rows[1:]])


if __name__ == "__main__":
    unittest.main()
