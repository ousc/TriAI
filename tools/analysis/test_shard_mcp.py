"""Run with python3 -m unittest discover -s tools/analysis -p test_shard_mcp.py."""
import io
import json
from pathlib import Path
import tempfile
import unittest
import zlib

from shard_catalog import Catalog, sha
from shard_mcp import View, encoded, serve


class TestView(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        root = Path(self.tmp.name)
        self.manifest, self.db = root / "policy.json", root / "view.db"
        self.evidence = root / "evidence"
        mounts = {"app": ["a" * 40, "b" * 40], "lib": ["c" * 40, "d" * 40]}
        approved = {"docs": "e" * 64, "source": "f" * 64}
        catalog = Catalog(str(self.db), "v1", mounts, approved)
        db = catalog.db
        db.executemany("INSERT INTO shard VALUES(?,?,'inventory')", approved.items())
        ends = []
        for i, (slot, path) in enumerate([("lib", "src2/no"), ("app", "doc.md"), ("lib", "src/main")], 1):
            commit, tree = mounts[slot]
            blob = sha(path.encode())
            batch = "docs" if slot == "app" else "source"
            db.execute("INSERT INTO file VALUES(?,?,?,?,?,?)", (i, slot, commit, tree, path, blob))
            db.execute("INSERT INTO origin VALUES(?,?)", (i, batch))
            db.execute("INSERT INTO content VALUES(?,?)", (blob, zlib.compress(path.encode())))
            for occ in (0, 1):
                db.execute("INSERT INTO site VALUES(?,1,'term','Alpha',?,'null')", (i, occ))
            ends.append(dict(slot=None if slot == "app" else slot, tree=tree, path=path, blob=blob, start=1, end=1))
        catalog.seal()
        db.commit()
        db.close()
        rows = []
        for target in [ends[0], ends[2]]:
            obj = {"kind": "约束诊断", "from": ends[1], "to": target}
            rows.append(dict(kind=obj["kind"], source=dict(ends[1], commit=mounts["app"][0]),
                             target=dict(target, commit=mounts["lib"][0]),
                             status="candidate", trace=sha(encoded(["source-inventory/11/", obj]).encode())))
        self.evidence.write_text(encoded(rows))
        self.policy = dict(release="v1", mounts=mounts, directories={"app": [], "lib": ["src/"]},
                           shards={k: {"sha256": v} for k, v in approved.items()},
                           database_sha256=sha(self.db.read_bytes()),
                           evidence=[dict(path="evidence", sha256=sha(self.evidence.read_bytes()))])
        self.manifest.write_text(encoded(self.policy))

    def view(self):
        view = View(self.manifest, self.db)
        self.addCleanup(view.db.close)
        return view

    def test_filter_before_paging_exact_pin_and_revocation(self):
        v = self.view()
        args = dict(kind="term", prefix="Al", limit=1)
        hits = []
        while True:
            page = v.call("triai_sites", args)
            hits.extend((h["path"], h["occurrence"]) for h in page["rows"])
            if not page["next_cursor"]:
                break
            args["cursor"] = page["next_cursor"]
            with self.assertRaises(ValueError):
                v.call("triai_sites", dict(args, prefix="Ze"))
        self.assertEqual(hits, [("doc.md", 0), ("doc.md", 1), ("src/main", 0), ("src/main", 1)])
        self.assertEqual(v.call("triai_source", dict(slot="lib", path="src/main"))["lines"], ["src/main"])
        for path in ["src2/no", "../src/main", "/src/main"]:
            with self.assertRaises(ValueError):
                v.call("triai_source", dict(slot="lib", path=path))
        with self.assertRaises(ValueError):
            v.call("triai_source", dict(slot="lib", path="src/main", commit="e" * 40))
        self.manifest.write_text("{}")
        with self.assertRaises(ValueError):
            v.call("triai_catalog", {})

    def test_handshake_and_two_sided_evidence(self):
        frames = [dict(id=1, method="initialize"), dict(method="notifications/initialized"),
                  dict(id=2, method="tools/call", params=dict(name="triai_evidence", arguments={})) ]
        out = io.StringIO()
        serve(self.view(), [encoded(dict(m, jsonrpc="2.0")) for m in frames], out)
        result = json.loads(out.getvalue().splitlines()[1])["result"]
        self.assertEqual([r["target"]["path"] for r in result["structuredContent"]["rows"]], ["src/main"])

    def test_tampering(self):
        self.evidence.write_text("[]")
        with self.assertRaises(ValueError):
            View(self.manifest, self.db)
        self.db.write_bytes(b"truncated")
        with self.assertRaises(ValueError):
            View(self.manifest, self.db)
