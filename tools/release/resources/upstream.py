"""Verify separately reviewed root licenses missing from the locked archives."""
import hashlib
import json
import re

from inventory import regular, require, snapshot
from verify_artifacts import unique_object


def read_bytes(folder, name, expected):
    path = regular(folder, name)
    before = snapshot(path)
    require(before[2] <= 1024 * 1024, "oversized upstream input: " + name)
    data = path.read_bytes()
    require(snapshot(path) == before and hashlib.sha256(data).hexdigest() == expected,
            "upstream input changed: " + name)
    return data


def verify(folder, expected, archives, native_notice, runtime_notice):
    manifest = json.loads(read_bytes(folder, "upstream.json", expected), object_pairs_hook=unique_object)
    rust = archives["lbug"]
    parser = archives["tree-sitter"]
    # The native project has its own source tree and version, but no Git
    # revision in the crate. Only the reviewer can attest the tag resolution.
    targets = {
        "lbug": (rust["repository"], rust["version"], rust["commit"], native_notice),
        "ladybug": ("https://github.com/LadybugDB/ladybug", rust["embedded_version"], None,
                    native_notice),
        "tree-sitter": (parser["repository"], parser["version"], parser["commit"], runtime_notice),
    }
    require(isinstance(manifest, dict) and set(manifest) == set(targets), "missing upstream record")
    for name, (repo, version, commit, notice) in targets.items():
        record = manifest[name]
        fields = {"repository", "version", "commit", "path", "sha256"}
        if commit is None:
            fields.add("tag")
        require(isinstance(record, dict) and set(record) == fields and record["repository"] == repo
                and record["version"] == version and record["path"] in ("LICENSE", "LICENSE.md", "LICENSE.txt")
                and re.fullmatch(r"[0-9a-f]{40}", record["commit"]) and record["commit"].strip("0"),
                "unexpected upstream provenance: " + name)
        if commit is None:
            require(record["tag"] == "v" + version, "unexpected Ladybug tag")
        else:
            require(record["commit"] == commit, "unexpected upstream commit: " + name)
        data = read_bytes(folder, "upstream/" + name + ".LICENSE", record["sha256"])
        require(data.decode("utf-8").strip() and b"\0" not in data and data in notice,
                "missing original upstream license: " + name)
    return manifest
