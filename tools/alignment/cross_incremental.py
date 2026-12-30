#!/usr/bin/env python3
"""Controlled source-only deltas on fixed real input, with no injected edges.

python3 tools/alignment/cross_incremental.py INPUT_DIR ALIGNMENT_BINARY NEW_DIR
Only point extraction is cached. Higher layers and all negative reads are
regenerated. The experiment tests discovery and withdrawal, not a proof of
program behavior or cross-file call resolution.
"""
import argparse
import hashlib
import json
from pathlib import Path

from incremental import build, compare, rows, save, sha

# Acceptance fixtures only. The binary sees ordinary files in a fresh catalog.
DOC = ("app", "docs/Chapter_12_Exceptions.md")
CHECK = ("compiler", "src/Sema/TypeCheckExpr/TryExpr.cpp")
LOWER = ("compiler", "src/Sema/Desugar/AfterTypeCheck/TryExpr.cpp")
LIB = ("runtime", "stdlib/libs/std/core/resource.cj")
LLVM = ("llvm", "llvm/include/llvm/ADT/ArrayRef.h")
BEFORE = b"!typeManager.IsSubtype(vd->GetTy(), resourceTy)"
AFTER = BEFORE[1:]


def digest(data):
    return hashlib.sha256(data).hexdigest()


def encode(value):
    return json.dumps(value, sort_keys=True, ensure_ascii=False,
                      separators=(",", ":")).encode()


def source_files(root):
    snapshot = json.loads((root / "snapshot.json").read_bytes())
    catalog = root / "catalog.jsonl"
    if sha(catalog) != snapshot["catalog"]:
        raise ValueError("catalog mismatch")
    pins = {r["repo"]: r["commit"] for r in snapshot["repositories"]}
    files = {}
    wanted = {DOC, CHECK, LOWER, LIB, LLVM}
    with catalog.open("rb") as records, (root / "inputs.bin").open("rb") as data:
        for line in records:
            record = json.loads(line)
            file = record["file"]
            key = file["repo"], file["path"]
            if key not in wanted:
                continue
            if key in files or pins[key[0]] != file["commit"]:
                raise ValueError(f"duplicate or unpinned input: {key}")
            data.seek(record["offset"])
            source = data.read(record["size"])
            if digest(source) != record["hash"]:
                raise ValueError(f"blob mismatch: {key}")
            files[key] = (record, source)
    if wanted != files.keys():
        raise ValueError(f"missing samples: {wanted-files.keys()}")
    return snapshot["catalog"], files


def capture_sample(out, parent, files, members, invert=False):
    out.mkdir()
    records, changes, origins = [], [], []
    with (out / "inputs.bin").open("wb") as pack:
        for key in sorted(members):
            original, source = files[key]
            file = original["file"].copy()
            origins.append(dict(file=file.copy(), sha256=original["hash"], oid=original["oid"]))
            if key == CHECK and invert:
                if source.count(BEFORE) != 1:
                    raise ValueError("mutation site no longer unique")
                pos = source.index(BEFORE)
                source = source.replace(BEFORE, AFTER)
                changes.append(dict(repo=key[0], path=key[1], start=pos, end=pos+len(BEFORE),
                                    original=BEFORE.decode(), replacement=AFTER.decode(),
                                    mutated=digest(source)))
            records.append(dict(file=file, hash=digest(source), role=original["role"],
                                size=len(source), offset=pack.tell()))
            pack.write(source)
    # A controlled edit moves the whole owning repository to a distinct,
    # deliberately non-Git revision. Do not relabel edits with a real commit.
    for record in records:
        file = record["file"]
        edits = [c for c in changes if c["repo"] == file["repo"]]
        if edits:
            file["commit"] = "derived-sha256:" + digest(encode([file["commit"], edits]))
    catalog = b"".join(encode(r)+b"\n" for r in records)
    (out / "catalog.jsonl").write_bytes(catalog)
    save(out / "snapshot.json", dict(kind="controlled-source-subset/1", catalog=digest(catalog),
                                    parent_catalog=parent, origins=origins, changes=changes))


def inspect(root):
    duties = rows(root, "duties")
    points = rows(root, "points")
    result = {}
    for task in rows(root, "tasks"):
        if task["state"] == "grammar_production":
            continue
        row = duties[task["duty"]]
        d = row["duty"]
        if row["file"]["repo"] != DOC[0]:
            continue
        retained = []
        for i in task["retained"]:
            item = points[i]
            g = item["point"]["guard"]
            retained.append((item["file"]["repo"], item["file"]["path"], g["line"], g["text"]))
        result[row["key"]] = dict(span=d["span"], read=task["read"],
                                  keys={k:(n,bytes(h).hex()) for k,n,h in task["keys"]},
                                  retained=retained)
    return result


def witnesses(before, after, target):
    if before.keys() != after.keys() or not before:
        raise ValueError("expected stable nonempty document obligations")
    records = []
    for id_, old in before.items():
        new = after[id_]
        delta = {k:[val, new["keys"][k]] for k,val in old["keys"].items()
                 if k in new["keys"] and val != new["keys"][k]}
        negative = [k for k,(a,b) in delta.items() if a[0] == 0 < b[0]]
        def guards(row):
            return [x for x in row["retained"] if x[:2] == target]
        def peers(row):
            # Keep exact file/guard identities, not numeric point IDs which
            # may shift after insertion. Ranks are one-based within a duty.
            return [(rank, g) for rank, g in enumerate(row["retained"], 1)
                    if g[0] == target[0] and g[:2] != target]
        ranks = [peers(old), peers(new)]
        if delta or guards(old) != guards(new) or ranks[0] != ranks[1]:
            records.append(dict(duty=id_, span=old["span"], negative=negative,
                                same_repo_other_file_ranks=ranks,
                                postings=delta, reads=[old["read"],new["read"]],
                                before=guards(old), after=guards(new)))
    return records


def main(source, binary, out):
    parent, files = source_files(source)
    out.mkdir()
    save(out / "empty.json", [])
    report = dict(binary=sha(binary), source_catalog=parent, calls="none", cases={})
    core = {DOC, LIB, LLVM}
    cache = out / "shared"
    # Controlled progression followed by complete rollback.
    stages = [
        ("base", core, False, None),
        ("add_checker", core | {CHECK}, False, CHECK),
        ("add_lowering", core | {CHECK, LOWER}, False, LOWER),
        ("invert_checker", core | {CHECK, LOWER}, True, CHECK),
        ("undo_inversion", core | {CHECK, LOWER}, False, CHECK),
        ("remove_checker", core | {LOWER}, False, CHECK),
        ("rollback", core, False, LOWER),
    ]
    seen, previous, failures = set(), {}, []
    for name, members, invert, target in stages:
        root = out / name
        root.mkdir()
        capture_sample(root / "input", parent, files, members, invert)
        inc = build(binary, root, root/"input", cache, "incremental")
        clean = build(binary, root, root/"input", root/"fresh", "clean")
        errors = compare(inc, clean)
        current = inspect(root/"incremental")
        units = {r["key"] for r in rows(root/"incremental", "units")}
        if inc["reused"] != len(seen & units) or clean["reused"]:
            errors.append("cache reuse")
        seen.update(units)
        evidence = witnesses(previous, current, target) if target else []
        if target and not any(r["before"] != r["after"] for r in evidence):
            errors.append("no changed candidate guard")
        if name == "add_checker" and not any(
                "resource" in r["negative"] and "resource" in r["span"]["text"].lower()
                and r["reads"][0] != r["reads"][1]
                and any("resource" in g[-1].lower() for g in r["after"])
                for r in evidence):
            errors.append("no negative resource read reconsidered with retrieved guard")
        peers_changed = sum(a != b for a,b in
                            (r["same_repo_other_file_ranks"] for r in evidence))
        if name in ("add_lowering", "remove_checker") and not peers_changed:
            errors.append("no ranking response in the other compiler file")
        if name == "invert_checker" and not any(
                any(BEFORE.decode() in s[-1] for s in r["before"])
                and any(AFTER.decode() in s[-1] and BEFORE.decode() not in s[-1] for s in r["after"])
                for r in evidence):
            errors.append("edited predicate not retrieved")
        if name in ("rollback", "undo_inversion"):
            prior = "base" if name == "rollback" else "add_lowering"
            errors.extend("rollback "+x for x in compare(inc, report["cases"][prior]["clean"]))
        save(root/"witnesses.json", evidence)
        result = dict(incremental=inc, clean=clean, errors=errors, witnesses=sha(root/"witnesses.json"),
                      changed_other_file_rankings=peers_changed,
                      changed_reads=sum(r["reads"][0]!=r["reads"][1] for r in evidence),
                      empty_to_nonempty=sum(bool(r["negative"]) for r in evidence),
                      changed_target_candidates=sum(r["before"]!=r["after"] for r in evidence))
        report["cases"][name] = result
        save(out/"report.json", report)
        print(name, inc["reused"], result["empty_to_nonempty"], result["changed_target_candidates"], errors, flush=True)
        previous = current
        if errors:
            failures.append(name)
    if report["binary"] != sha(binary) or failures:
        raise RuntimeError(f"unstable binary or failed cases: {failures}")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    for arg in ("input", "binary", "out"):
        parser.add_argument(arg, type=Path)
    args = parser.parse_args()
    main(args.input.resolve(), args.binary.resolve(), args.out.resolve())
