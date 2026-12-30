"""Offline projection of host-approved, immutable inventory receipts into SQLite.

Pass the expected release, a trusted {slot:[commit,tree]} binding and an
iterable of (batch, approved_sha256, bytes). Never accept pins from a shard.
Each transaction commits one resumable shard. Readers require a sealed view.
"""
import base64
import hashlib
import json
import sqlite3
import zlib


def sha(data):
    return hashlib.sha256(data).hexdigest()


def require(ok):
    if not ok:
        raise ValueError("inconsistent shard or version binding")


class Catalog:
    def __init__(self, path, release, mounts, approved):
        self.db = sqlite3.connect(path, uri=True)
        self.db.execute("PRAGMA cache_size=-131072")
        self.db.execute("PRAGMA journal_mode=WAL")
        self.mounts = dict(mounts)
        self.release = release
        self.approved = dict(approved)
        require(self.approved and self.mounts)
        self.version = sha(json.dumps(["shards/1", release, mounts, approved],
                                      sort_keys=True).encode())
        self.db.executescript("""
        CREATE TABLE IF NOT EXISTS cohort(version PRIMARY KEY);
        CREATE TABLE IF NOT EXISTS shard(batch PRIMARY KEY, digest, inventory);
        CREATE TABLE IF NOT EXISTS content(blob PRIMARY KEY, compressed);
        CREATE TABLE IF NOT EXISTS file(id INTEGER PRIMARY KEY, slot, revision,
            tree, path, blob, UNIQUE(slot,path));
        CREATE TABLE IF NOT EXISTS origin(file,batch,PRIMARY KEY(file,batch));
        CREATE TABLE IF NOT EXISTS site(file,line,kind,name,occurrence,rule,
            PRIMARY KEY(file,occurrence,kind,line,name)) WITHOUT ROWID;

        """)
        with self.db:
            self.db.execute("INSERT OR IGNORE INTO cohort VALUES(?)", (self.version,))
            require(self.db.execute("SELECT version FROM cohort").fetchall() == [(self.version,)])

    def missing(self):
        return self.approved.keys() - {r[0] for r in self.db.execute("SELECT batch FROM shard")}

    def reuse(self, previous):
        """Copy only unchanged approved shards into a new version.

        A changed commit/tree requires fresh material. Postings with no live
        origin disappear even when another shard contains an identical blob.
        Cross-file decisions are never copied; redo joins on the new scope.
        """
        from pathlib import Path
        require(not previous.missing())
        if self.mounts != previous.mounts or self.release != previous.release:
            return 0
        keep = sorted(b for b in self.missing()
                      if previous.approved.get(b) == self.approved[b])
        if not keep:
            return 0
        path = previous.db.execute("PRAGMA database_list").fetchone()[2]
        require(path)
        db = self.db
        db.execute("ATTACH DATABASE ? AS old", (Path(path).as_uri() + "?mode=ro",))
        try:
            with db:
                require(db.execute("SELECT version FROM old.cohort").fetchall() == [(previous.version,)])
                db.execute("CREATE TEMP TABLE keep(batch PRIMARY KEY, digest)")
                db.executemany("INSERT INTO keep VALUES(?,?)", [(b, self.approved[b]) for b in keep])
                db.execute("""INSERT INTO main.shard SELECT s.* FROM old.shard s
                    JOIN keep USING(batch,digest)""")
                require(not set(keep).intersection(self.missing()))
                db.execute("""CREATE TEMP TABLE live AS SELECT DISTINCT f.*
                    FROM old.file f JOIN old.origin o ON o.file=f.id JOIN keep USING(batch)""")
                db.execute("""INSERT OR IGNORE INTO main.file(slot,revision,tree,path,blob)
                    SELECT slot,revision,tree,path,blob FROM live""")
                db.execute("""CREATE TEMP TABLE ids AS SELECT l.id AS src,f.id AS dst
                    FROM live l JOIN main.file f USING(slot,revision,tree,path,blob)""")
                require(db.execute("SELECT (SELECT count(*) FROM ids)=(SELECT count(*) FROM live)").fetchone()[0])
                db.execute("""INSERT OR IGNORE INTO main.content
                    SELECT c.* FROM live JOIN old.content c USING(blob)""")
                db.execute("""INSERT INTO main.origin SELECT dst,o.batch
                    FROM ids JOIN old.origin o ON o.file=src JOIN keep USING(batch)""")
                db.execute("""INSERT OR IGNORE INTO main.site SELECT dst,line,kind,name,occurrence,rule
                    FROM ids JOIN old.site s ON s.file=src""")
        finally:
            for table in ("ids", "live", "keep"):
                db.execute("DROP TABLE IF EXISTS temp." + table)
            db.execute("DETACH DATABASE old")
        return len(keep)

    def stage(self, batch, raw):
        require(sha(raw) == self.approved[batch])
        pkg = json.loads(raw)
        require(pkg["release"] == self.release)
        ids = {i: json.loads(v)[0] for i, tag, v in pkg["dictionary"]
               if tag in ("tree", "path", "blob")}
        objects = dict(pkg["objects"])
        key, = [k for k in objects if str(k).startswith("source-inventory/")]
        data = base64.b64decode(objects[key], validate=True)
        prefix, release, sites, _ = json.loads(data)
        require(prefix == "source-inventory/10/" and key == prefix + sha(data)
                and release == self.release)
        files, fresh = {}, set()
        with self.db as db:
            db.execute("INSERT INTO shard VALUES(?,?,?)", (batch, sha(raw), key))
            for table, args in pkg["rows"]:
                if table != "fileIn":
                    continue
                tree, _, path, blob = args
                slot, name = json.loads(ids[path])
                path = bytes(name).decode()
                commit, root = self.mounts[slot or "app"]
                body = base64.b64decode(objects[blob], validate=True)
                digest = sha(body)
                require(root == ids[tree] and digest == ids[blob])
                label = slot or "app"
                require(slot != "app")
                cur = db.execute("INSERT OR IGNORE INTO file(slot,revision,tree,path,blob) VALUES(?,?,?,?,?)",
                                 (label, commit, root, path, digest))
                if cur.rowcount:
                    fresh.add(cur.lastrowid)
                    db.execute("INSERT OR IGNORE INTO content VALUES(?,?)",
                               (digest, zlib.compress(body, 1)))
                fid, actual = db.execute("SELECT id,blob FROM file WHERE slot=? AND path=?",
                                         (label, path)).fetchone()
                require(actual == digest)
                files[slot, root, path, digest] = fid
                db.execute("INSERT INTO origin VALUES(?,?)", (fid, batch))
            for s in sites:
                tree, = json.loads(s["tree"])
                fid = files[s["slot"], tree, s["path"], s["blob"]]
                if fid in fresh:
                    db.execute("INSERT INTO site VALUES(?,?,?,?,?,?)",
                               (fid, s["line"], s["kind"], s["name"], s["occurrence"],
                                json.dumps(s["rule_text"])))

    def seal(self):
        require(not self.missing())
        self.db.execute("CREATE INDEX IF NOT EXISTS posting ON site(kind,name,file)")
        self.db.execute("CREATE INDEX IF NOT EXISTS paths ON file(path,slot)")

    def lookup(self, kind, name):
        require(not self.missing())
        return self.db.execute("""
            SELECT slot,revision,path,blob,line,occurrence,rule FROM site
            JOIN file ON file.id=site.file WHERE kind=? AND name=?
            ORDER BY slot,path,line,occurrence""", (kind, name)).fetchall()

    def source(self, slot, path):
        require(not self.missing())
        digest, compressed = self.db.execute("""
            SELECT file.blob,compressed FROM file JOIN content USING(blob)
            WHERE slot=? AND path=?""", (slot, path)).fetchone()
        body = zlib.decompress(compressed)
        require(sha(body) == digest)
        return body

    def endpoint(self, slot, path, start, end, revision, digest):
        """Require the exact pinned source even when importing old proposals."""
        require(not self.missing())
        tree, = self.db.execute(
            "SELECT tree FROM file WHERE slot=? AND path=? AND revision=? AND blob=?",
            (slot, path, revision, digest)).fetchone() or (None,)
        require(tree and 1 <= start <= end)
        return dict(slot=None if slot == "app" else slot, tree=tree, path=path,
                    start=start, end=end, blob=digest)

    def diagnostics(self, document_slot, producers):
        """Retrieve guard candidates by scoped terms and action vocabulary.

        A declaration or a lexical match cannot verify a guard. The joint
        Rust verifier independently reads the actual branch and diagnostic.
        """
        import re
        from collections import defaultdict
        require(not self.missing())
        postings = defaultdict(dict)
        docs = {}
        scopes = defaultdict(dict)
        for path, rev, digest, line, term in self.db.execute("""
                SELECT path,revision,blob,line,name FROM site JOIN file ON file.id=site.file
                WHERE slot=? AND kind='term' ORDER BY path,line,name""", (document_slot,)):
            if not path.endswith((".md", ".markdown", ".mdx", ".mdown")):
                continue
            if path not in docs:
                docs[path] = self.source(document_slot, path).decode().split("\n")
            doc = docs[path][line-1].lower()
            if not re.search(r"\b(cannot|must|only|shall|forbidden|illegal|error)\b|不得|必须|禁止|错误", doc):
                continue
            key = term.lower().strip("@")
            if len(key) >= 4 and key.isascii() and key.isidentifier():
                words = {w.rstrip("s") for w in re.findall("[a-z]{4,}", doc)}
                postings[key][path, line] = (rev, digest, words)
                for word in words:
                    scopes[word][path, line] = (rev, digest, words)
        pattern = re.compile(r"^\s*(?:diag\.Diagnose|ParseDiagnoseRefactor)\([^;]*?\b(?:DiagKind|DiagKindRefactor)::(\w+)\s*,")
        for slot in sorted(set(producers) - {document_slot}):
            for path, rev, digest in self.db.execute(
                    "SELECT path,revision,blob FROM file WHERE slot=? ORDER BY path", (slot,)):
                if not path.endswith((".cpp", ".cc", ".h", ".hpp", ".cxx", ".hxx")):
                    continue
                raw = self.source(slot, path)
                if b"DiagKind" not in raw:
                    continue
                lines = raw.decode().split("\n")
                for n, text in enumerate(lines, 1):
                    match = pattern.match(text)
                    if not match:
                        continue
                    tokens = set(re.findall("[a-z]{4,}", match[1].lower())) - {
                        "sema", "parse", "must", "cannot", "error", "should", "with", "have"}
                    guard_text = " ".join(lines[max(0,n-4):n-1])
                    guard = set(re.findall("[a-z]{4,}", re.sub(r"([a-z])([A-Z])", r"\1 \2", guard_text).lower()))
                    tokens = {w.rstrip("s") for w in tokens}
                    localized = {key: postings[key] for key in (tokens | guard) & postings.keys()}
                    for key in (guard & tokens) & scopes.keys():
                        localized[key] = scopes[key]
                    seen = set()
                    for key in sorted(localized):
                        for loc, (revision, blob, words) in localized[key].items():
                            if loc in seen or len(words & tokens) < (2 if loc in postings.get(key, {}) else 3):
                                continue
                            seen.add(loc)
                            doc, line = loc
                            yield dict(kind="约束诊断",
                                       **{"from": self.endpoint(document_slot, doc, line, line, revision, blob)},
                                       to=self.endpoint(slot, path, n, n, rev, digest))

    def plan(self, proposals):
        """Collect a minimal FileSizes allowlist and inputs for joint::bind."""
        units, inputs = {}, {}
        for p in proposals:
            for end in (p["from"], p["to"]):
                slot = end["slot"] or "app"
                rev, tree = self.mounts[slot]
                path = end["path"]
                require(end == self.endpoint(slot, path, end["start"], end["end"], rev, end["blob"]))
                units[slot, path] = end["blob"]
            inputs[json.dumps(p, sort_keys=True)] = p
        return {"catalog": self.version, "mounts": self.mounts,
                "files": [[s, p, units[s, p]] for s, p in sorted(units)],
                "proposals": [inputs[k] for k in sorted(inputs)]}


def main():
    import argparse
    from pathlib import Path
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("manifest", type=Path, help="trusted host JSON with release, mounts, shards")
    parser.add_argument("database", type=Path)
    parser.add_argument("--documents")
    parser.add_argument("--producer", action="append")
    parser.add_argument("--proposals", type=Path)
    opt = parser.parse_args()
    manifest = json.loads(opt.manifest.read_bytes())
    shards = manifest["shards"]
    catalog = Catalog(opt.database, manifest["release"], manifest["mounts"],
                      {b: x["sha256"] for b, x in shards.items()})
    for batch in sorted(catalog.missing()):
        catalog.stage(batch, (opt.manifest.parent / shards[batch]["path"]).read_bytes())
    catalog.seal()
    proposals = json.loads(opt.proposals.read_bytes()) if opt.proposals else []
    if opt.documents and opt.producer:
        proposals.extend(catalog.diagnostics(opt.documents, opt.producer))
    print(json.dumps(catalog.plan(proposals), sort_keys=True))


if __name__ == "__main__":
    main()
