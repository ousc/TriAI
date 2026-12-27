"""Failure paths of the gate, using synthetic malformed reports only."""
import tempfile
import unittest
from pathlib import Path

from exchange import digest
from golden import check_answer, fixture_set, require_files


class GoldenGuards(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.cases = fixture_set("d"*40)

    def test_full_input_identity(self):
        names = {f"R{i:02d}-{sign}" for i in range(1,86) for sign in ("positive","negative")}
        self.assertEqual(names, {name for name, (b, _) in self.cases.items() if b["scope"] == "core"})
        with tempfile.TemporaryDirectory() as tmp:
            files = Path(tmp)
            for name in names - {"R79-positive"}:
                (files / (name+".json")).touch()
            with self.assertRaisesRegex(ValueError, "incomplete"):
                require_files(files, names)

    def test_invalid_is_not_empty(self):
        for key in ("R77-positive", "production-identity-gap", "production-missing-source"):
            batch, error = self.cases[key]
            ask, select = batch["cases"]
            answers = [dict(id=ask["id"],release=ask["release"],kind="error",value=error),
                       dict(id=select["id"],release=select["release"],kind="rows",value=[])]
            report = dict(batch_sha256=digest(batch),backend="malformed",version="x",answers=answers)
            with self.assertRaisesRegex(ValueError, "rejected package"):
                check_answer(batch, error, report)

    def test_missing_or_unsorted_enumeration(self):
        batch, truth = self.cases["R01-positive"]
        ask, select = batch["cases"]
        report = dict(batch_sha256=digest(batch),backend="malformed",version="x",
                      answers=[dict(id=ask["id"],release=ask["release"],kind="member",value=truth)])
        with self.assertRaisesRegex(ValueError, "incomplete"):
            check_answer(batch, truth, report)
        report["answers"].append(dict(id=select["id"],release=select["release"],
                                      kind="rows",value=[[1,1,1],[0,0,0]]))
        with self.assertRaisesRegex(ValueError, "bad order"):
            check_answer(batch, truth, report)


if __name__ == "__main__":
    unittest.main()
