"""Validate independently recompiled Clang evidence for VA1 relocation."""
import hashlib
import json
import shutil
import sys
from pathlib import Path


def digest(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def verify(source, archive):
    lock = json.loads((archive / "compiler-evidence.lock.json").read_bytes())
    files = archive / "compiler-evidence"
    manifest = files / "manifest.json"
    for key, path in [("catalog", source / "catalog.jsonl"),
                      ("source_snapshot_sha256", source / "snapshot.json"),
                      ("sha256", manifest)]:
        if lock[key] != digest(path):
            raise ValueError(f"{path}: incorrect {key} for this input")
    data = json.loads(manifest.read_bytes())
    if not data["units"] or data["format"] != lock["format"]:
        raise ValueError("empty or mismatched AST manifest")
    def identity(file):
        return tuple(file[k] for k in ("repo", "commit", "path", "config"))
    with (source / "catalog.jsonl").open() as catalog:
        hashes = {identity(row["file"]): row["hash"]
                  for row in map(json.loads, catalog) if "hash" in row}
    for i, unit in enumerate(data["units"]):
        if unit["source"] != hashes[identity(unit["file"])]:
            raise ValueError(f"source mismatch for unit {i}")
        if unit["sha256"] != digest(files / f"{i}.ast"):
            raise ValueError(f"corrupt AST unit {i}")
    return data["compiler"], len(data["units"])


def attach(original, relocated, derived, edits):
    if not (original / "compiler-evidence.lock.json").exists():
        if derived:
            raise ValueError("original input lacks a compiler evidence lock")
        return
    if not derived:
        raise ValueError("missing independently compiled AST for the relocated input")
    compiler, count = verify(original, original)
    if verify(relocated, derived) != (compiler, count):
        raise ValueError("compiler or compilation unit count changed")
    def units(root):
        path = root / "compiler-evidence" / "manifest.json"
        return json.loads(path.read_bytes())["units"]

    moved = {(e["path"], e["old_hash"]): e["destination"] for e in edits}
    for left, right in zip(units(original), units(derived)):
        old = left["file"]["path"]
        new = moved.get((old, left["source"]), old)
        if right["file"] != dict(left["file"], path=new):
            raise ValueError(f"unexpected compilation unit for {old}")
        if right["argv"] != [new if arg == old else arg for arg in left["argv"]]:
            raise ValueError(f"compiler arguments changed for {old}")
        if left["status"] or right["status"]:
            raise ValueError(f"incomplete compilation for {old}")
    files = relocated / "compiler-evidence"
    files.mkdir()
    shutil.copy2(derived / "compiler-evidence.lock.json", relocated)
    for name in ["manifest.json", *(f"{i}.ast" for i in range(count))]:
        shutil.copy2(derived / "compiler-evidence" / name, files)
    verify(relocated, relocated)


if __name__ == "__main__":
    print(verify(Path(sys.argv[1]), Path(sys.argv[2])))
