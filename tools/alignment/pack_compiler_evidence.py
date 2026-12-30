"""Attach frozen Clang JSON evidence to a fresh copy of an alignment input.

python3 tools/alignment/pack_compiler_evidence.py INPUT ARCHIVE MANIFEST_SHA256 NEW_INPUT

ARCHIVE contains a static-ast/1 manifest.json and zero-based numbered N.ast
files. Supply a digest from the trusted compilation record. No recorded argv
is executed. Replay attests static declarations for that compilation only.
"""
import argparse
import hashlib
import json
from pathlib import Path
import tempfile


def copy_and_hash(src, dest):
    if src.is_symlink() or not src.is_file():
        raise ValueError(f"expected regular file: {src}")
    digest = hashlib.sha256()
    with src.open("rb") as reader, dest.open("xb") as writer:
        while chunk := reader.read(1024 * 1024):
            digest.update(chunk)
            writer.write(chunk)
    return digest.hexdigest()


def pack(source, archive, pin, output):
    if output.exists() or output.is_symlink():
        raise FileExistsError(output)
    if source.is_symlink() or archive.is_symlink():
        raise ValueError("expected physical input and archive directories")
    with tempfile.TemporaryDirectory(dir=output.parent) as temp:
        root = Path(temp) / "input"
        evidence = root / "compiler-evidence"
        evidence.mkdir(parents=True)
        name = "manifest.json"
        if copy_and_hash(archive / name, evidence / name) != pin:
            raise ValueError("manifest digest mismatch")
        manifest = json.loads((evidence / name).read_bytes())
        if (manifest["format"] != "static-ast/1" or not manifest["compiler"].strip()
                or not manifest["units"]):
            raise ValueError("invalid static compiler archive")
        pending = {}
        for index, unit in enumerate(manifest["units"]):
            file = unit["file"]
            args = unit["argv"]
            key = file["repo"], file["path"]
            if (key in pending or unit["status"] != 0 or args[-1] != file["path"]
                    or "-ast-dump=json" not in args or "-fsyntax-only" not in args):
                raise ValueError(f"invalid compiler record for {key}")
            name = f"{index}.ast"
            if copy_and_hash(archive / name, evidence / name) != unit["sha256"]:
                raise ValueError(f"AST digest mismatch for {key}")
            pending[key] = unit
        snap = copy_and_hash(source / "snapshot.json", root / "snapshot.json")
        catalog = copy_and_hash(source / "catalog.jsonl", root / "catalog.jsonl")
        if json.loads((root / "snapshot.json").read_bytes())["catalog"] != catalog:
            raise ValueError("snapshot catalog mismatch")
        copy_and_hash(source / "inputs.bin", root / "inputs.bin")
        with (root / "inputs.bin").open("rb") as data, (root / "catalog.jsonl").open("rb") as rows:
            for line in rows:
                row = json.loads(line)
                file = row["file"]
                key = file["repo"], file["path"]
                if key not in pending:
                    continue
                unit = pending.pop(key)
                if row["role"] != "source" or unit["file"] != file or unit["source"] != row["hash"]:
                    raise ValueError(f"source identity mismatch for {key}")
                data.seek(row["offset"])
                if hashlib.sha256(data.read(row["size"])).hexdigest() != row["hash"]:
                    raise ValueError(f"source bytes mismatch for {key}")
        if pending:
            raise ValueError(f"missing source for {next(iter(pending))}")
        lock = dict(format=manifest["format"], sha256=pin, source_snapshot_sha256=snap, catalog=catalog)
        (root / "compiler-evidence.lock.json").write_bytes((json.dumps(lock, sort_keys=True) + "\n").encode())
        for path in root.rglob("*"):
            if path.is_file():
                path.chmod(0o444)
        root.rename(output)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("source", type=Path)
    parser.add_argument("archive", type=Path)
    parser.add_argument("pin")
    parser.add_argument("output", type=Path)
    pack(**vars(parser.parse_args()))
