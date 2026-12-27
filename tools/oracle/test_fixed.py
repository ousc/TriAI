import tempfile
import unittest
from pathlib import Path

from exchange import loads, validate
from fixtures.fixed import export, fixed_cases, production_cases
from small_domain import catalog


class Fixed(unittest.TestCase):
    def test_impact_uses_the_certified_declaration_pair(self):
        for b, _ in fixed_cases("b"*64):
            atom = b["cases"][0]["input"]
            if atom[1] == "R71":
                _, _, _, old, new, _ = atom
                self.assertIn(["completeDomain", [old, new]], b["package"]["rows"])
                self.assertNotEqual(old, new)

    def test_complete_catalog(self):
        signatures = (Path(__file__).resolve().parents[2] / "lean/model/columns.txt").read_text()
        arities = {line.split("(")[0]: line.count(",") + 1 for line in signatures.splitlines()}
        rules = catalog()
        seen = {}
        for b, expected in fixed_cases("b" * 40):
            validate(b)
            case = b["cases"][0]
            _, name, *args = case["input"]
            self.assertEqual(len(args), rules[name], name)
            for table, values in b["package"]["rows"]:
                self.assertEqual(len(values), arities[table], (name, table))
                self.assertTrue(set(values) <= set(b["package"]["ids"]))
            self.assertNotIn(case["id"], seen)
            seen[case["id"]] = expected
        self.assertEqual(len(seen), 170)
        for name in rules:
            self.assertIs(seen[name + "-negative"], False)
            self.assertEqual(seen[name + "-positive"], "INVALID_BASE" if name == "R77" else True)

    def test_conflicting_reason(self):
        cases = {b["cases"][0]["id"]: b for b, _ in fixed_cases("b" * 40)}
        conflict = cases["R62-negative"]["package"]["rows"]
        self.assertIn(["reasonStatement", [0, 0, 0, 0, 1]], conflict)
        self.assertIn(["reasonStatement", [1, 0, 0, 0, 0]], conflict)
        state = cases["R79-positive"]["cases"][0]["input"]
        self.assertEqual(state, ["atom", "R79", 0, 0, 0, 0, 3])

    def test_independent_answers(self):
        self.assertEqual([v for _, v in production_cases("b"*40)],
                         [True, False, "BAD_SOURCE", "BAD_PACKAGE"])
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp) / "cases"
            export(root, "b"*40)
            index = loads((root / "expected.json").read_bytes())
            self.assertEqual(len(index), 174)
            for name, entry in index.items():
                b = loads((root / "inputs" / (name + ".json")).read_bytes())
                validate(b)
                self.assertEqual(entry["package_sha256"], b["package_sha256"])
                self.assertNotIn("expected", b)


if __name__ == "__main__":
    unittest.main()
