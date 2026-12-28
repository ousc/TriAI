"""Import an independently approved local model after Rust worker acceptance."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import shutil
import tempfile

if __package__:
    from .inventory import TARGETS, digest, encode, regular, require
else:
    from inventory import TARGETS, digest, encode, regular, require
from verify_artifacts import snapshot, unique_object

ASSETS = ("license", "weights", "tokenizer", "runtime", "launcher")


def checked_record(path, expected):
    before = snapshot(path)
    require(before[2] <= 65536, "oversized approval record")
    raw = path.read_bytes()
    require(snapshot(path) == before and hashlib.sha256(raw).hexdigest() == expected,
            "unapproved or changed " + path.name)
    result = json.loads(raw.decode("utf-8"), object_pairs_hook=unique_object)
    require(isinstance(result, dict), "expected an approval object")
    return result


def verify(folder, record, receipt):
    snapshot(folder, folder=True)
    manifest = regular(folder, "installation.json")
    require(manifest.stat().st_size <= 1_048_576, "oversized installation manifest")
    data = manifest.read_bytes()
    require(hashlib.sha256(data).hexdigest() == record["manifest_sha256"], "wrong model manifest")
    spec = json.loads(data, object_pairs_hook=unique_object)
    require(set(spec) == {"model","license_id","dimensions",*ASSETS}
            and type(spec["dimensions"]) is int and 1 <= spec["dimensions"] <= 65536
            and spec["model"].strip() and spec["license_id"] == record["license_id"],
            "model identity or license mismatch")
    files = {"installation.json": record["manifest_sha256"]}
    report = dict(format="triai-embed-acceptance/1", manifest=record["manifest_sha256"],
                  model=spec["model"], license=spec["license_id"], dimensions=spec["dimensions"],
                  workers_completed=2, distinct_finite_vectors=True)
    for role in ASSETS:
        asset = spec[role]
        require(set(asset) == {"file","sha256"}, "invalid model asset")
        name = asset["file"]
        path = regular(folder, name)
        snapshot(path)
        require(name.casefold() not in {p.casefold() for p in files}
                and digest(path) == asset["sha256"], "duplicate or changed " + role)
        if role == "license":
            require(path.read_text(encoding="utf-8").strip(), "missing model license")
        if role == "launcher" and os.name != "nt":
            require(os.access(path, os.X_OK), "launcher not executable")
        files[name] = asset["sha256"]
        report[role + "_sha256"] = asset["sha256"]
    require(encode(report) == encode(receipt), "worker acceptance mismatch")
    for path in folder.rglob("*"):
        require(not path.is_symlink() and (path.is_dir() or path.relative_to(folder).as_posix() in files),
                "unlisted model file")
    return files


def install(target, source, review, approval_sha256, destination):
    snapshot(review, folder=True)
    approval = regular(review, "model-approval.json")
    record = checked_record(approval, approval_sha256)
    require(target in TARGETS
            and set(record) == {"schema","target","manifest_sha256","receipt_sha256","license_id",
                                "source","version","offline_import"}
            and record["schema"] == "triai-offline-model/1" and record["target"] == target
            and record["offline_import"] is True and record["source"].startswith("https://")
            and record["version"].strip() and record["license_id"].strip().lower()
            not in {"", "unknown", "unlicensed", "none", "noassertion", "n/a", "unspecified",
                    "undefined", "null", "tbd", "no license"}, "missing offline approval")
    acceptance = regular(review, "acceptance.json")
    receipt = checked_record(acceptance, record["receipt_sha256"])
    files = verify(source, record, receipt)
    require(not destination.exists() and not destination.is_symlink(), "installation already exists")
    destination.parent.mkdir(mode=0o700, parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=destination.parent) as tmp:
        out = Path(tmp) / "installation"
        out.mkdir(mode=0o700)
        for name, expected in files.items():
            copy = out / name
            copy.parent.mkdir(parents=True, exist_ok=True)
            original = regular(source, name)
            with original.open("rb") as src, copy.open("xb") as dst:
                shutil.copyfileobj(src, dst)
            copy.chmod(0o700 if os.access(original, os.X_OK) else 0o600)
            require(digest(copy) == expected, "changed model copy")
        verify(out, record, receipt)
        out.rename(destination)
    return dict(target=target, manifest=record["manifest_sha256"],
                receipt_sha256=record["receipt_sha256"], status="IMPORTED")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("target", choices=TARGETS)
    parser.add_argument("source", type=Path)
    parser.add_argument("review", type=Path)
    parser.add_argument("approval_sha256")
    parser.add_argument("destination", type=Path)
    print(json.dumps(install(**vars(parser.parse_args())), sort_keys=True))
