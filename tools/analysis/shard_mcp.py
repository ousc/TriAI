#!/usr/bin/env python3
"""Offline MCP stdio for a sealed shard_catalog view.

The host, never an MCP caller, supplies the trusted manifest, a checkpointed
database and optional approved evidence files. Stop this process to revoke
the snapshot. A change of version or scope requires a fresh process.
"""
import argparse
import hashlib
import json
from pathlib import Path
import secrets
import sqlite3
import sys
import zlib
from collections import OrderedDict


def check(ok, message="Invalid arguments"):
    if not ok:
        raise ValueError(message)


def encoded(value):
    return json.dumps(value, ensure_ascii=False, separators=(",", ":"), allow_nan=False)


def sha(data):
    return hashlib.sha256(data).hexdigest()


def text(value):
    check(type(value) is str and 0 < len(value) <= 4096 and "\0" not in value)
    value.encode("utf-8")
    return value


def relative(path):
    check("\\" not in text(path) and all(s not in ("", ".", "..") for s in path.split("/")))
    return path


def stat(path):
    s = path.stat()
    return s.st_dev, s.st_ino, s.st_size, s.st_mtime_ns, s.st_ctime_ns


def frozen_database(path, digest):
    path = path.resolve(strict=True)
    stamp = stat(path)
    wal = Path(str(path) + "-wal")
    check(not wal.exists() or wal.stat().st_size == 0, "Checkpoint the database first")
    h = hashlib.sha256()
    with path.open("rb") as f:
        for chunk in iter(lambda: f.read(1024 * 1024), b""):
            h.update(chunk)
    check(h.hexdigest() == digest, "Database approval mismatch")
    db = sqlite3.connect(path.as_uri() + "?mode=ro&immutable=1", uri=True)
    db.execute("PRAGMA trusted_schema=OFF")
    db.execute("PRAGMA query_only=ON")
    check(stamp == stat(path))
    return db, stamp


S = {"type": "string", "minLength": 1, "maxLength": 4096}
N = {"type": "integer", "minimum": 1}
PAGE = {"cursor": S, "limit": {**N, "maximum": 50}}
TOOLS = {
    "triai_catalog": ("List pinned repositories, allowed directories and inventory kinds.", {}, []),
    "triai_sites": (
        "Look up observations across repositories by kind (e.g. external-symbol, term, "
        "production, grammar-rule, obligation). Filter by exact name OR prefix, slot or path. "
        "Observations are not confirmed relationships.",
        {**PAGE, "kind": S, "slot": S, "path": S, "name": S, "prefix": S}, ["kind"]),
    "triai_evidence": (
        "Read cross-repository evidence. slot, path and line must match the same endpoint. "
        "Candidate means unverified. static_verified does not assert runtime execution.",
        {**PAGE, "slot": S, "path": S, "line": N, "trace": S, "kind": S, "status": S}, []),
    "triai_source": (
        "Read pinned UTF-8 source lines by repository slot and exact repository-relative path. "
        "Pass commit and blob from the previous result to require an exact match.",
        {"slot": S, "path": S, "start": N, "count": {**N, "maximum": 100},
         "commit": S, "blob": S}, ["slot", "path"]),
}


class View:
    def __init__(self, manifest, database):
        self.manifest = manifest.resolve(strict=True)
        self.database = database.resolve(strict=True)
        self.policy_stamp = stat(self.manifest)
        m = json.loads(self.manifest.read_bytes())
        self.mounts, self.release = m["mounts"], text(m["release"])
        self.approved = {b: x["sha256"] for b, x in m["shards"].items()}
        check(self.approved and self.mounts)
        self.version = sha(json.dumps(["shards/1", self.release, self.mounts, self.approved],
                                      sort_keys=True).encode())
        self.directories = {}
        for slot, roots in m.get("directories", {}).items():
            check(slot in self.mounts and type(roots) is list)
            if roots:
                self.directories[slot] = sorted({relative(text(d).rstrip("/")) for d in roots})
        self.db, self.db_stamp = frozen_database(self.database, m["database_sha256"])
        check(self.db.execute("SELECT version FROM cohort").fetchall() == [(self.version,)])
        check(dict(self.db.execute("SELECT batch,digest FROM shard")) == self.approved)
        check(self.db.execute("SELECT 1 FROM sqlite_master WHERE type='index' AND name='posting'").fetchone())
        for slot, rev, tree in self.db.execute("SELECT DISTINCT slot,revision,tree FROM file"):
            check(self.mounts[slot] == [rev, tree])
        self.edges = {}
        for ref in m.get("evidence", []):
            raw = (self.manifest.parent / ref["path"]).read_bytes()
            check(sha(raw) == ref["sha256"])
            for item in json.loads(raw):
                self.add_evidence(item)
        self.kinds = []
        last = ""
        while True:
            found = self.db.execute("SELECT kind FROM site INDEXED BY posting WHERE kind>? "
                                    "ORDER BY kind LIMIT 1", (last,)).fetchone()
            if not found:
                break
            last, = found
            self.kinds.append(last)
        self.pages = OrderedDict()

    def permitted(self, slot, path):
        return slot in self.mounts and (slot not in self.directories or any(
            path.startswith(d + "/") for d in self.directories[slot]))

    def location(self, slot, path):
        check(self.permitted(slot, relative(path)))
        row = self.db.execute("SELECT id,blob FROM file WHERE slot=? AND path=?", (slot, path)).fetchone()
        check(row)
        fid, blob = row
        batches = [b for b, in self.db.execute(
            "SELECT batch FROM origin WHERE file=? ORDER BY batch", (fid,))]
        check(batches and all(b in self.approved for b in batches))
        commit, tree = self.mounts[slot]
        return dict(slot=slot, commit=commit, tree=tree, path=path, blob=blob, batches=batches)

    def add_evidence(self, item):
        # Verify the same serialised proposal identity as Rust joint::encode.
        proposal = {"kind": item["kind"]}
        row = dict(kind=item["kind"], status=item["status"], trace=item["trace"])
        for side, key in (("source", "from"), ("target", "to")):
            e = item[side]
            slot = "app" if e["slot"] is None else e["slot"]
            if not self.permitted(slot, e["path"]):
                return
            f = self.location(slot, e["path"])
            check(all(e[k] == f[k] for k in ("commit", "tree", "blob")))
            check(type(e["start"]) is int and type(e["end"]) is int and 1 <= e["start"] <= e["end"])
            row[side] = dict(f, start=e["start"], end=e["end"])
            proposal[key] = {k: e[k] for k in ("slot", "tree", "path", "blob", "start", "end")}
        trace = sha(encoded(["source-inventory/11/", proposal]).encode())
        check(trace == row["trace"] and row["status"] in ("candidate", "static_verified"))
        check(self.edges.setdefault(trace, row) == row)

    def inventory(self, args, after):
        conditions, params = ["s.kind=?"], [args["kind"]]
        for field, key in (("slot", "f.slot"), ("path", "f.path"), ("name", "s.name")):
            if field in args:
                conditions.append(key + "=?")
                params.append(args[field])
        if "prefix" in args:
            check("name" not in args)
            conditions.append("s.name>=?")
            params.append(args["prefix"])
        if after:
            conditions.append("(s.name,s.file,s.occurrence,s.line)>(?,?,?,?)")
            params.extend(after)
        for slot, dirs in self.directories.items():
            parts = ["f.slot!=?"]
            params.append(slot)
            for directory in dirs:
                parts.append("instr(f.path,?)=1")
                params.append(directory + "/")
            conditions.append("(" + " OR ".join(parts) + ")")
        # Exact paths use the file primary key; scanning millions of
        # observations for one explicitly requested source is unnecessary.
        tables = ("file f CROSS JOIN site s ON s.file=f.id" if "path" in args
                  else "site s INDEXED BY posting CROSS JOIN file f ON f.id=s.file")
        sql = ("SELECT s.name,s.file,s.occurrence,s.line,f.slot,f.path,s.rule FROM "
               + tables + " WHERE "
               + " AND ".join(conditions) + " ORDER BY s.name,s.file,s.occurrence,s.line")
        for name, fid, occ, line, slot, path, rule in self.db.execute(sql, params):
            if not name.startswith(args.get("prefix", "")):
                return
            loc = self.location(slot, path)
            yield dict(loc, kind=args["kind"], name=name, line=line, occurrence=occ,
                       rule=json.loads(rule)), (name, fid, occ, line)

    def evidence(self, args, after):
        for trace in sorted(self.edges):
            if after and trace <= after:
                continue
            row = self.edges[trace]
            if any(row[k] != args[k] for k in ("kind", "status", "trace") if k in args):
                continue
            for side in ("source", "target"):
                e = row[side]
                if any(e[k] != args[k] for k in ("slot", "path") if k in args):
                    continue
                if "line" not in args or e["start"] <= args["line"] <= e["end"]:
                    yield row, trace
                    break

    def source(self, args):
        loc = self.location(args["slot"], args["path"])
        check(all(loc[k] == args[k] for k in ("commit", "blob") if k in args))
        compressed, = self.db.execute("SELECT compressed FROM content WHERE blob=?", (loc["blob"],)).fetchone()
        raw = zlib.decompress(compressed)
        check(sha(raw) == loc["blob"])
        lines = raw.decode("utf-8").split("\n")
        if not lines[-1]:
            lines.pop()
        start = args.get("start", 1)
        check(start <= max(1, len(lines)))
        end = min(len(lines), start + args.get("count", 20) - 1)
        return dict(loc, start=start, lines=[v[:-1] if v.endswith("\r") else v for v in lines[start-1:end]],
                    next_start=end + 1 if end < len(lines) else None)

    def call(self, name, args):
        check(name in TOOLS and type(args) is dict)
        _, schema, required = TOOLS[name]
        check(set(required) <= args.keys() <= schema.keys())
        for k, v in args.items():
            if schema[k]["type"] == "integer":
                check(type(v) is int and 0 < v <= schema[k].get("maximum", 2**63 - 1))
            else:
                text(v)
        if "slot" in args:
            check(args["slot"] in self.mounts)
        if "path" in args:
            relative(args["path"])
        self.authorize()
        if name == "triai_catalog":
            result = dict(mounts=self.mounts, directories=self.directories,
                          kinds=self.kinds, evidence=len(self.edges))
        elif name == "triai_source":
            result = self.source(args)
        else:
            key = (name, {k: v for k, v in args.items() if k != "cursor"})
            after = None
            if "cursor" in args:
                saved, after = self.pages[args["cursor"]]
                check(key == saved)
            query = self.inventory if name == "triai_sites" else self.evidence
            rows, size, cursor = [], 0, None
            for row, pos in query(args, after):
                size += len(encoded(row).encode())
                if len(rows) >= args.get("limit", 10) or size > 256 * 1024:
                    check(rows)
                    cursor = secrets.token_urlsafe(24)
                    self.pages[cursor] = key, after
                    if len(self.pages) > 256:
                        self.pages.popitem(last=False)
                    break
                rows.append(row)
                after = pos
            result = dict(rows=rows, next_cursor=cursor)
        check(len(encoded(result).encode()) < 512 * 1024)
        self.authorize()
        return dict(result, catalog=self.version, release=self.release)

    def authorize(self):
        check(stat(self.manifest) == self.policy_stamp and stat(self.database) == self.db_stamp)


def serve(view, frames, out):
    initialized = ready = False
    for frame in frames:
        reply = {"jsonrpc": "2.0", "id": None}
        try:
            check(len(frame) <= 1024 * 1024)
            request = json.loads(frame)
            check(type(request) is dict and request.get("jsonrpc") == "2.0")
            method, params = request.get("method"), request.get("params", {})
            check(type(params) is dict and type(method) is str)
            if "id" not in request:
                if method == "notifications/initialized" and initialized:
                    ready = True
                continue
            check(type(request["id"]) in (str, int))
            reply["id"] = request["id"]
            if method == "initialize" and not initialized:
                initialized = True
                reply["result"] = dict(protocolVersion="2025-06-18", capabilities={"tools": {}},
                                       serverInfo=dict(name="triai-catalog", version="1"))
            elif method == "ping":
                reply["result"] = {}
            elif ready and method == "tools/list":
                reply["result"] = {"tools": [
                    dict(name=k, description=desc, annotations={"readOnlyHint": True},
                         inputSchema=dict(type="object", properties=fields, required=required,
                                          additionalProperties=False))
                    for k, (desc, fields, required) in TOOLS.items()]}
            elif ready and method == "tools/call":
                try:
                    value = view.call(params["name"], params.get("arguments", {}))
                    reply["result"] = dict(isError=False, structuredContent=value,
                                           content=[dict(type="text", text=encoded(value))])
                except (KeyError, TypeError, ValueError, sqlite3.Error, OSError, zlib.error, OverflowError):
                    reply["result"] = dict(isError=True, content=[
                        dict(type="text", text="无法读取。请核对仓库范围、版本、查询参数和分页游标。")])
            else:
                reply["error"] = dict(code=-32601, message="Method unavailable")
        except json.JSONDecodeError:
            reply["error"] = dict(code=-32700, message="Parse error")
        except (TypeError, ValueError, RecursionError):
            reply["error"] = dict(code=-32600, message="Invalid request")
        print(json.dumps(reply, separators=(",", ":")), file=out, flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("manifest", type=Path)
    parser.add_argument("database", type=Path)
    opts = parser.parse_args()
    # MCP clients should be able to handshake and inspect the tool list
    # while the large snapshot has not yet been requested. Data remains
    # unavailable until the complete approval check succeeds.
    class Session:
        view = None

        def call(self, name, args):
            if self.view is None:
                self.view = View(opts.manifest, opts.database)
            return self.view.call(name, args)

    serve(Session(), sys.stdin.buffer, sys.stdout)


if __name__ == "__main__":
    main()
