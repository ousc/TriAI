"""Positive, negative and drift checks for the generated execution plan."""
import json
import re
import unittest

from compile_plan import ATOMS, PLAN, ROOT, SPECIAL, Lower, check_schema, compile_plan, encoded, read


class PlanTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.plan = compile_plan()
        cls.rules = {r["name"]: r for r in cls.plan["rules"]}

    def test_deterministic_and_current(self):
        self.assertEqual(encoded(compile_plan()), encoded(self.plan))
        self.assertEqual(json.loads(read(PLAN)), self.plan)
        self.assertEqual(set(self.rules) & ATOMS, ATOMS)
        self.assertEqual(len(self.rules) - len(ATOMS), 39)
        special = {k for k, r in self.rules.items() if r["body"]["op"] == "special"}
        self.assertEqual(special, set(SPECIAL))
        self.assertEqual(len(special), 13)

    def test_slots_lexical_scope_and_big_naturals(self):
        body = Lower({"f": 3}, {}).lower("test", ["a"],
            "ex(x, ex(y, f(a, x, y)) and ex(y, y == 18446744073709551616))")["body"]
        left, right = body["body"]["args"]
        self.assertEqual([arg["slot"] for arg in left["body"]["args"]], [0, 1, 2])
        self.assertEqual(right["body"]["args"], [{"op": "var", "slot": 2},
                                                {"op": "nat", "value": "18446744073709551616"}])

    def test_forbid_unknowns_and_bad_binders(self):
        for expression in ["missing(a)", "future(a)", "f(a,a)", "f(b)", "f(True)", "f(-1)",
                           "f(a ** 2)", "a != 0", "a < 1 < 2", "f(a=a)", "ex(a,f(a))",
                           "ex(x,f(x)) and f(x)", "ex(f(a))", "f.__call__(a)", "@f"]:
            with self.subTest(expr=expression), self.assertRaises(ValueError):
                Lower({"f": 1}, {}).lower("test", ["a"], expression)

    def test_bad_special_bindings(self):
        with self.assertRaisesRegex(ValueError, "signature mismatch"):
            Lower({}, {}).lower("balanced", ["t", "x", "y"], "@enterCall localFlow leaveCall")
        with self.assertRaisesRegex(ValueError, "missing special declaration"):
            Lower({}, {}).lower("typed", ["a"], "a == 0")

    def test_special_and_transitive_read_sets(self):
        self.assertTrue({"literalType", "sameType", "typeVariable", "typeDecl", "renderedType"}
                        <= set(self.rules["R19"]["reads"]))
        self.assertTrue({"ruleHead", "premise"} <= set(self.rules["R47"]["reads"]))
        self.assertIn("candidateAt", self.rules["R68"]["reads"])
        self.assertNotIn("completeCandidates", self.rules["R68"]["reads"])
        self.assertIn("completeCandidates", self.rules["R69"]["reads"])

    def test_review_dependencies(self):
        tables = self.plan["tables"]
        self.assertEqual((len(tables), sum(t["arity"] for t in tables)), (162, 425))
        for path, pattern in [("relations", r"^## (R[0-9]{2})"),
                              ("evaluation", r"^\| \[(R[0-9]{2})\]")]:
            names = re.findall(pattern, read(ROOT / f"spec/{path}.md"), re.MULTILINE)
            self.assertEqual(sorted(names), sorted(ATOMS))
        item = {"candidateAt", "taskInput", "candidateItem", "published", "rejected"}
        group = item | {"rangeAtDoc", "completeCandidates", "releaseNo", "completeRanges", "docRange"}
        for name, expected in [("R68", item), ("R69", group)]:
            self.assertEqual(set(self.rules[name]["reads"]), expected, name)
            self.assertEqual({t["name"] for t in tables if name in t["readers"]}, expected, name)
        schema = read(ROOT / "spec/schema.md")
        line = next(s for s in schema.splitlines() if 'id="docRange"' in s)
        stale = schema.replace(line, line.replace("[R69](relations.md#R69)", ""))
        with self.assertRaisesRegex(ValueError, "reverse dependency mismatch: docRange.*R69"):
            check_schema(stale, tables)

    def test_reverse_dependency_drift(self):
        schema = read(ROOT / "spec/schema.md")
        bad = schema.replace("[R69](relations.md#R69)", "", 1)
        with self.assertRaisesRegex(ValueError, "reverse dependency mismatch"):
            check_schema(bad, self.plan["tables"])


if __name__ == "__main__":
    unittest.main()
