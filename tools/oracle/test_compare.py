from copy import deepcopy
import unittest

from compare import compare
from exchange import digest
from small_domain import catalog, check_coverage, generate
from test_exchange import sample


class Generate(unittest.TestCase):
    def test_all(self):
        p = dict(release="r", ids=[0, 1], rows=[])
        names = list(catalog())
        args = ("core", p, "1", "a"*40, 4, names)
        b = generate(*args)
        self.assertEqual(len(names), 85)
        self.assertEqual(len(b["cases"]), sum(2**k + 3**k for k in catalog().values()))
        self.assertEqual(digest(generate(*args)), digest(b))
        with self.assertRaises(ValueError):
            generate(*args, limit=len(b["cases"]) - 1)
        b["cases"].pop()
        with self.assertRaises(ValueError):
            check_coverage(b, names)

    def test_independent(self):
        p = dict(release="r", ids=[0, 1, 9], rows=[])
        b = generate("core", p, "1", "a"*40, 1, ["R01"])
        patterns = [c["input"][1] for c in b["cases"] if c["op"] == "select"]
        self.assertEqual(len(patterns), 64)
        self.assertEqual([r for r in patterns if r[:2] == [None, 9]],
                         [[None, 9, None], [None, 9, 0], [None, 9, 1], [None, 9, 9]])
        self.assertIn(["atom", "R01", 0, 9, 1], [c["input"] for c in b["cases"]])


class Compare(unittest.TestCase):
    def test_rows(self):
        b, r = sample()
        x = [0, 2, 10]
        y = [0, 10, 2]
        r["answers"][1]["value"] = [x, y]
        self.assertIsNone(compare(b, r, deepcopy(r)))
        for rows, kind, pos in [([y,x], "order", 1), ([x,x], "duplicate", 1),
                                ([x], "rows", 1), ([[1,2,10]], "binding", 0)]:
            other = deepcopy(r)
            other["answers"][1]["value"] = rows
            d = compare(b, r, other)
            self.assertEqual((d["id"],d["difference"],d["position"]), ("s", kind, pos))

    def test_errors_and_omission(self):
        b, r = sample()
        other = deepcopy(r)
        other["answers"].pop(1)
        self.assertEqual(compare(b, r, other)["difference"], "missing")
        other = deepcopy(r)
        other["answers"][0]["value"] = True
        self.assertEqual(compare(b, r, other)["difference"], "member")
        b["scope"] = "production"
        b["package"].update(schema="triai/1", parent=None, dictionary=[], objects=[],
                            sources=[], approvals=[])
        b["package_sha256"] = digest(b["package"])
        b["cases"][2]["release"] = r["answers"][2]["release"] = "unknown"
        r["batch_sha256"] = digest(b)
        other = deepcopy(r)
        r["answers"][2]["value"] = "NO_RELEASE"
        self.assertEqual(compare(b, r, other)["difference"], "error")


if __name__ == "__main__":
    unittest.main()
