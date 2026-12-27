import tempfile
import unittest
from pathlib import Path

from exchange import batch, digest
from reduce_failure import reduce, replay


def fixture():
    p = dict(release="demo", ids=[0, 1, 2, 3], rows=[
        ["refAt", [0, 0, 0, 1]], ["refAt", [0, 1, 1, 1]],
        ["treeOf", [1, 0]], ["typeDecl", [2]]])
    return batch("core", p, "triai/1", "a"*40, 23, [
        dict(id="extra", release="demo", op="ask", input=["atom", "R01", 0, 0, 1]),
        dict(id="target", release="demo", op="select", input=["R01", [0, None, None]])])


def legal(b):
    p = b["package"]
    return {0, 1} <= set(p["ids"]) and all(set(args) <= set(p["ids"]) for _, args in p["rows"])


def run(b):
    rows = b["package"]["rows"]
    matches = sorted({(w, repo, rev) for name, (w, branch, repo, rev) in
                      (row for row in rows if row[0] == "refAt")
                      if ["treeOf", [rev, 0]] in rows})
    def backend(broken):
        answers = []
        for c in b["cases"]:
            if c["op"] == "ask":
                kind, value = "member", (0, 0, 1) in matches
            else:
                kind, value = "rows", [list(x) for x in matches]
                if broken:
                    value = value[::-1] if len(value) == 2 else []
            answers.append(dict(id=c["id"], release="demo", kind=kind, value=value))
        return dict(backend="reversed" if broken else "sorted", version="fixture-1",
                    batch_sha256=digest(b), answers=answers)
    return backend(False), backend(True)


class Reduction(unittest.TestCase):
    def test_replay(self):
        with tempfile.TemporaryDirectory() as temp:
            archive = Path(temp) / "failure"
            result = reduce(fixture(), legal, run, archive)
            b = result["batch"]
            self.assertEqual(b["package"]["ids"], [0, 1])
            self.assertEqual(len(b["package"]["rows"]), 3)
            self.assertEqual([c["id"] for c in b["cases"]], ["target"])
            diff = replay(archive, legal, run)
            self.assertEqual((diff["difference"], diff["position"]), ("order", 1))
            def replaced(b):
                pair = run(b)
                pair[1]["version"] = "fixture-2"
                return pair
            with self.assertRaisesRegex(ValueError, "replay mismatch"):
                replay(archive, legal, replaced)
            with self.assertRaises(FileExistsError):
                reduce(fixture(), legal, run, archive)

    def test_reject_invalid(self):
        with tempfile.TemporaryDirectory() as temp:
            with self.assertRaisesRegex(ValueError, "no legal"):
                reduce(fixture(), lambda b: False, run, Path(temp) / "failure")


if __name__ == "__main__":
    unittest.main()
