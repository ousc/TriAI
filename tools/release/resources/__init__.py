"""Inventory every resource and license before copying to an isolated stage."""
from hashlib import sha256
import json
import re
import shutil

from verify_artifacts import digest, snapshot, unique_object

AGENT_FILES = (
    "skills/triai/SKILL.md", "skills/triai/references/queries.json",
    "clients/render.py", "clients/codex.toml", "clients/claude-code.json", "clients/cursor.json",
)


def require(condition, reason):
    if not condition:
        raise ValueError(reason)


def regular(root, name):
    require(isinstance(name,str) and name and "\\" not in name and ":" not in name, "path")
    parts = name.split("/")
    require(not any(p in ("", ".", "..") for p in parts), "unsafe resource path")
    path = root
    for part in parts:
        path = path/part
        require(not path.is_symlink(), "redirected resource")
    require(path.is_file() and path.stat().st_size, f"missing resource {name}")
    return path


def verify_resources(root, entries):
    return _verify_resources(root, entries, redistribute=True)


def verify_distribution_resources(root, entries, pin, target, version):
    """Verify the staged manifest, license texts and the platform-specific kit."""
    from resources.inventory import PINS, ROOT, TARGETS, inventory

    def checksum(value):
        return (isinstance(value, str) and re.fullmatch("[0-9a-f]{64}", value)
                and value.strip("0"))

    require(target in TARGETS and checksum(pin), "invalid platform or resource digest")
    manifest = regular(root.parent, "resources.json")
    before = snapshot(manifest)
    require(before[2] <= 65536, "oversized resource manifest")
    with manifest.open("rb") as source:
        raw = source.read(65537)
    require(len(raw) == before[2] and sha256(raw).hexdigest() == pin, "resource digest mismatch")
    parsed = json.loads(raw.decode("utf-8"), object_pairs_hook=unique_object)
    require(json.dumps(parsed, sort_keys=True) == json.dumps(entries, sort_keys=True),
            "resource manifest mismatch")
    require(verify_resources(root, entries) == "INDEX_NOT_READY", "unexpected bundled model")
    index = integration_index(root, entries)
    require(index.get("target") == target and index.get("version") == version
            and not index.get("validation_only") and index.get("redistribute", True) is True
            and "review" not in index, "wrong component inventory")
    require((target == "x86_64-unknown-linux-gnu") == ("static_openssl" not in index),
            "wrong static OpenSSL inventory")
    expected = inventory(target, index.get("static_openssl"))
    require(all(index.get(k) == v for k, v in expected.items()), "component inputs changed")
    for key in ("runner_lock_sha256", "grammar_manifest_sha256",
                "license_inputs_sha256", "upstream_sha256"):
        require(checksum(index.get(key)), "invalid component digest: " + key)
    require(index["runner_lock_sha256"] == digest(regular(ROOT, "tools/analysis/runner.lock")),
            "grammar runner lock mismatch")
    archives = index.get("archive_notices")
    packages = dict(expected["parser_runtime"], lbug=expected["native"])
    require(isinstance(archives, dict) and archives.keys() == packages.keys(),
            "incomplete dependency notices")
    for name, package in packages.items():
        row = archives[name]
        require(isinstance(row, dict) and row.get("version") == package["version"]
                and row.get("archive_sha256") == package["archive_sha256"]
                and isinstance(row.get("notices"), dict)
                and all(checksum(value) for value in row["notices"].values()),
                "dependency notice mismatch: " + name)
    syntax = "grammar/triai-syntax" + (".exe" if target.endswith("msvc") else "")
    paths = {"components.json", syntax}
    if target != "x86_64-unknown-linux-gnu":
        paths.update("integrations/" + name for name in AGENT_FILES)
        verify_agent_assets(root, entries)
    rows = {row["path"]: row for row in entries}
    require(rows.keys() == paths, "unexpected distribution resources")
    component = rows["components.json"]
    require(component["kind"] == "runtime" and component["version"] == version
            and component["license"] == "THIRD-PARTY-NOTICES.txt"
            and component["source"] != "triAI local validation only", "wrong component record")
    grammar = rows[syntax]
    require(grammar["kind"] == "grammar"
            and grammar["license"] == "grammar/THIRD-PARTY-NOTICES.txt"
            and grammar["source"] == " ".join(f"{p[0]}#{p[1]}" for p in PINS.values())
            and grammar["version"] == " + ".join(f"{k}@{p[2]}" for k, p in PINS.items()),
            "grammar source or version mismatch")
    for name in ("THIRD-PARTY-NOTICES.txt", "grammar/THIRD-PARTY-NOTICES.txt"):
        require(regular(root, name).stat().st_size <= 16 * 1024 * 1024,
                "notice exceeds native reader limit: " + name)
    require(snapshot(manifest) == before, "manifest changed during verification")
    return index


def verify_validation_resources(root, entries, pin):
    """Only for private validation trees. Never grant distribution approval."""
    require(re.fullmatch(r"[0-9a-f]{64}", pin) is not None, "invalid validation pin")
    encoded = json.dumps(entries, sort_keys=True).encode("utf-8")
    require(sha256(encoded).hexdigest() == pin and
            regular(root.parent, "resources.json").read_bytes() == encoded,
            "different validation manifest")
    status = _verify_resources(root, entries, redistribute=False)
    index = integration_index(root, entries)
    require(index.get("validation_only") is True and index.get("redistribute") is False
            and index.get("review", {}).get("status") == "pending", "not a local validation inventory")
    syntax = "grammar/triai-syntax" + (".exe" if index["target"].endswith("msvc") else "")
    paths = {"components.json", syntax}
    if index["target"] != "x86_64-unknown-linux-gnu":
        paths.update("integrations/" + name for name in AGENT_FILES)
        verify_agent_assets(root, entries)
    require({row["path"] for row in entries} == paths and status == "INDEX_NOT_READY"
            and all(row["kind"] == ("grammar" if row["path"] == syntax else "runtime")
                    for row in entries)
            and any(row["path"] == "components.json" and row["source"] == "triAI local validation only"
                    for row in entries), "unexpected validation resources")
    return status


def _verify_resources(root, entries, *, redistribute):
    require(isinstance(entries,list) and entries and not root.is_symlink(), "empty resources")
    known = set()
    seen = set()
    licenses = set()
    kinds = set()
    for item in entries:
        require(set(item) == {"path","kind","source","version","sha256","license","license_sha256","redistribute"},
                "resource fields")
        name = item["path"]
        require(item["kind"] in ("library","grammar","model","tool","runtime"), "resource kind")
        require(item["redistribute"] is redistribute, "distribution not confirmed")
        for key in ("source","version"):
            require(isinstance(item[key],str) and item[key].strip(), key)
        resource = regular(root,name)
        license_path = regular(root,item["license"])
        license_name = item["license"].casefold()
        require(name.casefold() not in seen | licenses and license_name not in seen
                and name.casefold() != license_name, "duplicate or overlapping resource and license")
        licenses.add(license_name)
        require(digest(resource) == item["sha256"], f"resource digest: {name}")
        require(license_path.read_text(encoding="utf-8").strip()
                and digest(license_path) == item["license_sha256"], "license text or digest")
        seen.add(name.casefold())
        known.update((name,item["license"]))
        kinds.add(item["kind"])
    for path in root.rglob("*"):
        require(not path.is_symlink(), "redirected resource")
        require(path.is_dir() or path.relative_to(root).as_posix() in known, "unlisted resource")
    require(len({p.casefold() for p in known}) == len(known), "case collision")
    return "model_included" if "model" in kinds else "INDEX_NOT_READY"


def integration_index(assets, entries):
    # verify_resources has checked the manifest. Hash the exact bytes we
    # parse as well, so a replacement after that check cannot supply pins.
    rows = [row for row in entries if row["path"] == "components.json"]
    require(len(rows) == 1 and rows[0]["kind"] == "runtime", "missing components inventory")
    component = regular(assets, "components.json")
    before = snapshot(component)
    require(before[2] <= 16 * 1024 * 1024, "component inventory too large")
    with component.open("rb") as source:
        raw = source.read(before[2] + 1)
    require(len(raw) == before[2] and snapshot(component) == before, "component inventory changed")
    require(sha256(raw).hexdigest() == rows[0]["sha256"], "components inventory changed")
    index = json.loads(raw.decode("utf-8"), object_pairs_hook=unique_object)
    pins = index.get("integrations") if isinstance(index, dict) else None
    require(isinstance(pins, dict) and set(pins) == set(AGENT_FILES)
            and all(isinstance(value, str) and re.fullmatch(r"[a-f0-9]{64}", value)
                    for value in pins.values()), "invalid integration inventory")
    return index


def verify_agent_assets(assets, entries):
    """After verify_resources, require the complete non-Linux agent kit."""
    index = integration_index(assets, entries)
    pins = index["integrations"]
    rows = {entry["path"]: entry for entry in entries}
    expected = {"integrations/" + name for name in AGENT_FILES}
    require({name for name in rows if name.casefold().startswith("integrations/")} == expected,
            "agent files differ from the component inventory")
    for name in AGENT_FILES:
        row = rows["integrations/" + name]
        require(row["kind"] == "runtime" and row["version"] == index["version"]
                and row["license"] == "THIRD-PARTY-NOTICES.txt"
                and row["sha256"] == pins[name] == digest(regular(assets, row["path"])),
                "agent file differs from component inventory: " + name)


def stage(root, entries, destination):
    status = verify_resources(root,entries)
    destination.mkdir()
    for item in entries:
        for key in ("path","license"):
            target = destination/item[key]
            target.parent.mkdir(exist_ok=True,parents=True)
            if not target.exists():
                shutil.copy2(regular(root,item[key]),target)
    verify_resources(destination,entries)
    return status
