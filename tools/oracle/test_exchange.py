import copy
import unittest

from exchange import batch, digest, encode, index, loads, validate


def sample():
    p = dict(release="r", ids=[0, 1, 2, 10, 2**100], rows=[])
    cases = [dict(id="m", release="r", op="ask", input=["atom", "R01", 0, 0, 2**100]),
             dict(id="s", release="r", op="select", input=["R01", [0, None, None]]),
             dict(id="e", release="r", op="ask", input=["atom"])]
    b = batch("core", p, "triai/1", "a"*40, 7, cases)
    r = dict(batch_sha256=digest(b), backend="fixture", version="1", answers=[
        dict(id="m", release="r", kind="member", value=False),
        dict(id="s", release="r", kind="rows", value=[]),
        dict(id="e", release="r", kind="error", value="BAD_QUERY")])
    return b, r


class Exchange(unittest.TestCase):
    def test_complete_git_object_ids(self):
        b, _ = sample()
        for length in (40, 64):
            validate(dict(b, commit="a" * length))
        for invalid in ("a"*39, "a"*41, "a"*63, "a"*65, "z"*64):
            with self.assertRaises(ValueError):
                validate(dict(b, commit=invalid))

    def test_roundtrip(self):
        b, r = sample()
        self.assertEqual(loads(encode(b)), b)
        self.assertEqual(loads(encode(r)), r)
        self.assertEqual(len(index(b, r)), 3)
        r["answers"].pop()
        self.assertNotIn("e", index(b, r))

    def test_invalid(self):
        for raw in ('{"x":1,"x":2}', '-0', '-1', '1e4', '0.1', 'NaN', 'Infinity'):
            with self.assertRaises(ValueError):
                loads(raw)
        for field, v in (("ids", [0, True]), ("ids", [0, 0]), ("ids", [10, 2])):
            b, _ = sample()
            b["package"][field] = v
            b["package_sha256"] = digest(b["package"])
            with self.assertRaises(ValueError):
                validate(b)

    def test_pairing(self):
        b, r = sample()
        for key, v in (("id", "s"), ("release", "other"), ("value", 0)):
            bad = copy.deepcopy(r)
            bad["answers"][0][key] = v
            with self.assertRaises(ValueError):
                index(b, bad)
        b["seed"] += 1
        with self.assertRaises(ValueError):
            index(b, r)
        b["cases"].append(b["cases"][0])
        with self.assertRaises(ValueError):
            validate(b)

    def test_scopes(self):
        b, r = sample()
        r["answers"][2]["value"] = "NO_RELEASE"
        with self.assertRaises(ValueError):
            index(b, r)
        b["scope"] = "production"
        with self.assertRaises(ValueError):
            validate(b)
        b["package"].update(schema="triai/1", parent=None, dictionary=[], objects=[],
                            sources=[], approvals=[])
        b["package_sha256"] = digest(b["package"])
        r["batch_sha256"] = digest(b)
        index(b, r)


if __name__ == "__main__":
    unittest.main()
