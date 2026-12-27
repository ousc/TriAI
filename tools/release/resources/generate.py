"""Generate one verified desktop resource tree. Does not fetch, run or approve any asset."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import tarfile
import tempfile

from inventory import (COMPONENTS, ROOT, TARGETS, approved, digest, encode, inventory,
                       load, regular, require)
from stage_grammar import stage
from resources import verify_agent_assets, verify_resources
from cached_notices import check_texts, collect
from npm_archives import check_inclusion
from upstream import verify as verify_upstream


def tauri_source(version, record):
    require(version == os.environ.get("TRIAI_TAURI_CLI_VERSION")
            and re.fullmatch(r"[0-9]+\.[0-9]+\.[0-9]+", version), "Tauri version mismatch")
    crate = f"tauri-cli-{version}"
    home = Path(os.environ.get("CARGO_HOME", Path.home() / ".cargo"))
    cache = home / "registry/cache"
    archives = list(cache.glob(f"index.crates.io-*/{crate}.crate"))
    require(len(archives) == 1, "expected a unique cached Tauri CLI archive")
    archive = regular(cache, archives[0].relative_to(cache).as_posix())
    require(record["source"] == f"https://crates.io/api/v1/crates/tauri-cli/{version}/download"
            and digest(archive) == record["sha256"], "unapproved Tauri CLI archive")
    # Read just the original embedded lock, never extract or execute the archive.
    with tarfile.open(archive, "r:gz") as bundle:
        locks = [m for m in bundle if m.name == f"{crate}/Cargo.lock"]
        require(len(locks) == 1 and locks[0].isfile() and 0 < locks[0].size < 8_388_608,
                "invalid Tauri CLI lock")
        with bundle.extractfile(locks[0]) as stream:
            require(hashlib.sha256(stream.read()).hexdigest() == record["lock_sha256"],
                    "Tauri CLI dependency lock mismatch")


def tool_notices(review, tools):
    require(isinstance(tools, list) and tools, "missing packaging tool review")
    names = set()
    notices = []
    for record in tools:
        name = record["name"]
        keys = {"name","version","source","sha256","license_sha256"}
        require(set(record) == (keys | {"lock_sha256"} if name == "tauri-cli" else keys)
                and re.fullmatch(r"[a-z0-9][a-z0-9._-]{0,100}", name) and name not in names
                and record["source"].startswith("https://") and record["version"].strip(),
                "invalid tool review")
        names.add(name)
        if name == "tauri-cli":
            tauri_source(record["version"], record)
        else:
            require(digest(regular(review, "tools/" + name)) == record["sha256"],
                    "changed packaging tool")
        license_file = regular(review, "tools/" + name + ".LICENSE")
        text = license_file.read_bytes()
        require(text.decode("utf-8").strip() and hashlib.sha256(text).hexdigest() == record["license_sha256"],
                "missing or changed tool license")
        notices.extend([name.encode(), text])
    require("tauri-cli" in names, "missing Tauri CLI")
    return notices


def generate(target, sealed, review, destination):
    require(not destination.exists() and not destination.is_symlink(), "destination exists")
    record = approved(review, target)
    inputs = inventory(target)
    require(hashlib.sha256(encode(inputs)).hexdigest() == record["inputs_sha256"], "inputs changed")
    notices = tool_notices(review, record["tools"])
    archive_inventory, archived = collect(inputs)
    dependencies = regular(review, "third-party.txt").read_bytes()
    require(hashlib.sha256(dependencies).hexdigest() == record["third_party_sha256"]
            and "lbug" in dependencies.decode("utf-8").lower(), "missing native dependency notice")
    check_texts(archived["native"], dependencies)
    check_inclusion(review, dependencies)
    project = regular(ROOT, "LICENSE").read_bytes()
    component = regular(COMPONENTS, "LICENSE").read_bytes()
    require(hashlib.sha256(project).hexdigest() == inputs["project_license"]
            and hashlib.sha256(component).hexdigest() == inputs["components"]["license_sha256"],
            "changed project or component license")
    grammar_record = regular(review, "grammar-approval.json")
    grammar = load(grammar_record)
    require(digest(grammar_record) == record["grammar_approval_sha256"]
            and grammar["cargo_lock"] == record["runner_lock_sha256"], "grammar approval mismatch")
    notice = regular(review, "grammar-notice.txt")
    notice_bytes = notice.read_bytes()
    require(hashlib.sha256(notice_bytes).hexdigest() == grammar["notice_sha256"]
            and "tree-sitter" in notice_bytes.decode("utf-8").lower(), "missing parser runtime notice")
    check_texts(archived["runtime"], notice_bytes)
    upstream = verify_upstream(review, record["upstream_sha256"], archive_inventory,
                               dependencies, notice_bytes)
    destination.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=destination.parent) as tmp:
        out = Path(tmp) / "reviewed"
        stage(sealed, target, notice, grammar, out)
        entries = load(out / "resources.json")
        assets = out / "assets"
        syntax = "grammar/triai-syntax" + (".exe" if target.endswith("msvc") else "")
        require(len(entries) == 1 and entries[0]["path"] == syntax and entries[0]["kind"] == "grammar"
                and entries[0]["sha256"] == grammar["binary_sha256"]
                and entries[0]["license"] == "grammar/THIRD-PARTY-NOTICES.txt"
                and entries[0]["license_sha256"] == grammar["notice_sha256"],
                "analyzer resource differs from the approved grammar")
        require(regular(assets, "grammar/THIRD-PARTY-NOTICES.txt").read_bytes() == notice_bytes,
                "grammar notices changed during staging")
        inputs.update(tools=record["tools"], runner_lock_sha256=grammar["cargo_lock"],
                      grammar_manifest_sha256=grammar["manifest_sha256"],
                      archive_notices=archive_inventory, upstream_licenses=upstream,
                      upstream_sha256=record["upstream_sha256"])
        index = assets / "components.json"
        index.write_bytes(encode(inputs))
        licenses = assets / "THIRD-PARTY-NOTICES.txt"
        licenses.write_bytes(b"\n\n".join([b"triAI",project,b"Kokonut UI",component,dependencies,*notices]))
        entries.append(dict(path=index.name, kind="runtime", source="triAI repository and reviewed dependency locks",
                            version=inputs["version"], sha256=digest(index), license=licenses.name,
                            license_sha256=digest(licenses), redistribute=True))
        # Linux installs these same reviewed bytes under usr/share/triai.
        if target != "x86_64-unknown-linux-gnu":
            for name, pin in sorted(inputs["integrations"].items()):
                relative = "integrations/" + name
                data = regular(ROOT, relative).read_bytes()
                require(hashlib.sha256(data).hexdigest() == pin, "agent input changed: " + name)
                path = assets / relative
                path.parent.mkdir(parents=True, exist_ok=True)
                with path.open("xb") as stream:
                    stream.write(data)
                entries.append(dict(path=relative, kind="runtime", source="triAI repository/" + relative,
                                    version=inputs["version"], sha256=pin, license=licenses.name,
                                    license_sha256=digest(licenses), redistribute=True))
        manifest = out / "resources.json"
        # stage_bundle.prepare serializes this list again. Tool::staged checks
        # the exact file digest, so the release pin must survive that rewrite.
        manifest.write_bytes(json.dumps(entries, sort_keys=True).encode("utf-8"))
        require(verify_resources(assets, load(manifest)) == "INDEX_NOT_READY", "unexpected bundled model")
        if target != "x86_64-unknown-linux-gnu":
            verify_agent_assets(assets, entries)
        out.rename(destination)
    return dict(target=target, resources_sha256=digest(destination / "resources.json"), model="INDEX_NOT_READY")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("target", choices=TARGETS)
    for name in ("sealed","review","destination"):
        parser.add_argument(name, type=Path)
    print(encode(generate(**vars(parser.parse_args()))).decode("utf-8"))
