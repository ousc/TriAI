"""Optional internal packaging input. Offline-import permission alone is insufficient.

The protected controller supplies TRIAI_MODEL_SOURCE, TRIAI_MODEL_REVIEW and
TRIAI_MODEL_DISTRIBUTION_SHA256 together. The last pins model-distribution.json
in the review directory, independently of the local installation and receipt.
"""
import os
from pathlib import Path
import re

from build_identity import load
from resources import require, verify_resources
from stage_bundle import binary
from verify_artifacts import digest, snapshot


def native_assets(assets, rows):
    """Only the pinned manifest can nominate the dynamically loaded runtime."""
    models = {row["path"]: row["sha256"] for row in rows
              if row["kind"] == "model" and row["redistribute"] is True}
    if not models:
        return {}
    snapshot(assets / "model", folder=True)
    manifest = assets / "model/installation.json"
    require(snapshot(manifest)[2] <= 1 << 20
            and digest(manifest) == models.get("model/installation.json"), "unbound model installation")
    spec = load(manifest)
    result = {}
    for role in ("runtime", "launcher"):
        name = "model/" + spec[role]["file"]
        require(name in models and models[name] == spec[role]["sha256"]
                and not any(part in ("", ".", "..") for part in name.split("/"))
                and not any(c in name for c in ("\\", ":")), "unapproved model executable path")
        path = assets / name
        for directory in path.parents:
            if directory == assets:
                break
            snapshot(directory, folder=True)
        snapshot(path)
        require(digest(path) == models[name], "changed model executable")
        result[role] = path
    require(len(set(result.values())) == 2, "reused model executable")
    return result


def include(assets, rows, target, info):
    require(not any(row["kind"] == "model" or
                    any(row[k].split("/")[0].casefold() == "model" for k in ("path", "license"))
                    for row in rows), "model requires separate approval")
    keys = ("TRIAI_MODEL_SOURCE", "TRIAI_MODEL_REVIEW", "TRIAI_MODEL_DISTRIBUTION_SHA256")
    if not any(key in os.environ for key in keys):
        return None
    require(all(os.environ.get(k) for k in keys), "incomplete model approval")
    from .offline_model import checked_record, install
    source, review = (Path(os.environ[k]) for k in keys[:2])
    for folder in (source, review):
        snapshot(folder, folder=True)
        require(folder.is_absolute() and folder.resolve(strict=True) == folder,
                "canonical model inputs required")
    record = checked_record(review / "model-distribution.json", os.environ[keys[2]])
    require(set(record) == {"schema", "target", "commit", "version", "approval_sha256", "redistribute"}
            and record["schema"] == "triai-model-distribution/1" and record["target"] == target
            and record["commit"] == info["commit"] and record["version"] == info["version"]
            and record["redistribute"] is True
            and re.fullmatch("[a-f0-9]{64}", record["approval_sha256"]),
            "model not cleared for distribution with this build")
    approval = checked_record(review / "model-approval.json", record["approval_sha256"])
    folder = assets / "model"
    pin = install(target, source, review, record["approval_sha256"], folder)["manifest"]
    spec = load(folder / "installation.json")
    launcher = "triai-embed-worker" + (".exe" if target.endswith("msvc") else "")
    require(spec["launcher"]["file"] == launcher, "unexpected embedding launcher")
    binary(folder / launcher, target)
    files = {"installation.json": pin}
    for role in ("tokenizer", "weights", "runtime", "launcher"):
        asset = spec[role]
        files[asset["file"]] = asset["sha256"]
    license = spec["license"]
    for path in folder.rglob("*"):
        snapshot(path, folder=path.is_dir())
        require(path.is_dir() or path.stat().st_nlink == 1, "shared model asset")
        if os.name != "nt":
            path.chmod(0o755 if path.is_dir() or path == folder / launcher else 0o644)
    if os.name != "nt":
        folder.chmod(0o755)
    for name, checksum in sorted(files.items()):
        rows.append(dict(path="model/" + name, kind="model", source=approval["source"],
                         version=approval["version"], sha256=checksum, redistribute=True,
                         license="model/" + license["file"], license_sha256=license["sha256"]))
    verify_resources(assets, rows)
    require(digest(folder / "installation.json") == pin, "model installation changed")
    return pin
