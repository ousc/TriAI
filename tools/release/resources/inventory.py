"""Read the actual in-tree inputs. This report never grants redistribution."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import sys
try:
    import tomllib
except ModuleNotFoundError:
    import tomli as tomllib

ROOT = Path(__file__).resolve().parents[3]
DIST = ROOT / "crates/analysis/tests/grammar_distribution"
sys.path[:0] = [str(ROOT / "tools/release"), str(DIST)]
from locks import PINS, RUNTIME, TARGETS, digest, load, regular, require, sources
from verify_artifacts import snapshot
from resources import AGENT_FILES, static_ssl

COMPONENTS = ROOT / "apps/desktop/src/components/kokonutui"
LOCKS = ("Cargo.lock", "apps/desktop/src-tauri/Cargo.lock", "pnpm-lock.yaml",
         "crates/search/lance/Cargo.lock", "crates/search/lance/daemon/Cargo.lock",
         "crates/search/workers/Cargo.lock")


def nested_license(path):
    """Collect SPDX-shaped texts as review material, not proof of a root license."""
    parent, _, name = path.rpartition("/")
    return (parent.rpartition("/")[2].lower() in ("licenses", "licences")
            and re.fullmatch(r"[a-z0-9][a-z0-9.-]*\+?\.(?:txt|md)", name, re.I | re.ASCII) is not None)


def encode(data):
    return (json.dumps(data, ensure_ascii=False, sort_keys=True, indent=2) + "\n").encode()


def inventory(target, ssl_record=None):
    require(target in TARGETS, "unknown target")
    config = load(ROOT / "crates/store/native-deps.json")
    native = config["lbug"]
    packages = tomllib.loads((ROOT / "Cargo.lock").read_text(encoding="utf-8"))["package"]
    found = [p for p in packages if p["name"] == "lbug"]
    require(len(found) == 1 and found[0]["version"] == native["version"]
            and found[0]["checksum"] == native["checksum"]
            and found[0]["source"] == "registry+https://github.com/rust-lang/crates.io-index",
            "lbug lock mismatch")
    paths = sorted(p.name for p in COMPONENTS.glob("*.tsx") if not p.name.endswith(".test.tsx"))
    require(paths, "missing desktop components")
    inputs = dict(schema="triai-resource-inputs/1", target=target,
                version=load(ROOT / "apps/desktop/package.json")["version"],
                locks={name: digest(regular(ROOT, name)) for name in LOCKS},
                integrations={name: digest(regular(ROOT, "integrations/" + name)) for name in AGENT_FILES},
                project_license=digest(regular(ROOT, "LICENSE")),
                native=dict(name="lbug", source=found[0]["source"], version=native["version"],
                            archive_sha256=native["checksum"], link=native["link"],
                            platform=config["targets"][target]),
                grammar={name: sources(name) for name in PINS},
                parser_runtime={name: dict(version=v, archive_sha256=h,
                                source=found[0]["source"]) for name, (v,h) in RUNTIME.items()},
                components=dict(source="https://kokonutui.com", license="MIT",
                                license_sha256=digest(regular(COMPONENTS, "LICENSE")),
                                origins_sha256=digest(regular(COMPONENTS, "README.md")),
                                adapted={name:digest(regular(COMPONENTS, name)) for name in paths}),
                model="INDEX_NOT_READY")
    if ssl_record is not None:
        static_ssl.validate(target, ssl_record)
        inputs["static_openssl"] = ssl_record
    return inputs


def reviewed_inputs(folder, target, notices):
    if target not in static_ssl.TARGETS:
        return inventory(target)
    record = load(regular(folder, "static-openssl.json"))
    static_ssl.validate(target, record)
    license_file = regular(folder, "openssl.LICENSE")
    require(0 < snapshot(license_file)[2] <= 1024 * 1024, "invalid OpenSSL license size")
    raw = license_file.read_bytes()
    require(raw.strip() and hashlib.sha256(raw).hexdigest() == record["license_sha256"]
            and raw in notices, "missing or altered OpenSSL notice")
    return inventory(target, record)


def approved_inputs(folder, target):
    snapshot(folder, folder=True)
    record = regular(folder, "approval.json")
    expected = os.environ.get("TRIAI_RESOURCES_SHA256")
    require(expected and digest(record) == expected, "missing or wrong independent approval digest")
    data = load(record)
    require(digest(record) == expected and isinstance(data, dict)
            and set(data) == {"schema", "target", "inputs_sha256", "runner_lock_sha256",
                              "grammar_approval_sha256", "third_party_sha256", "redistribute", "tools",
                              "upstream_sha256"}
            and data["schema"] == "triai-resource-approval/2" and data["target"] == target
            and data["redistribute"] is True, "resource review missing or mismatched")
    notices = regular(folder, "third-party.txt").read_bytes()
    require(hashlib.sha256(notices).hexdigest() == data["third_party_sha256"], "changed third-party.txt")
    inputs = reviewed_inputs(folder, target, notices)
    require(hashlib.sha256(encode(inputs)).hexdigest() == data["inputs_sha256"],
            "resource inventory changed")
    for key, name in [("runner_lock_sha256","runner.lock"), ("grammar_approval_sha256","grammar-approval.json"),
                      ("upstream_sha256","upstream.json")]:
        require(digest(regular(folder, name)) == data[key], "changed approval input: " + name)
    return data, inputs, notices


def approved(folder, target):
    return approved_inputs(folder, target)[0]


def check_native_ssl(folder, target, prefix, staged=None):
    _, inputs, _ = approved_inputs(folder, target)
    record = inputs["static_openssl"]
    static_ssl.check_libraries(target, prefix, record)
    if staged is not None:
        require((staged / "include/openssl").resolve(strict=True) == prefix / "include/openssl",
                "unexpected OpenSSL headers")
        for name, pin in record["libraries"].items():
            require(digest(regular(staged, "lib/" + name)) == pin, "unexpected staged OpenSSL archive")


def existing_notices():
    """Collect verbatim in-tree notices without inferring rights for missing dependencies."""
    blocks = [b"triAI", regular(ROOT, "LICENSE").read_bytes(), b"Kokonut UI",
              regular(COMPONENTS, "LICENSE").read_bytes()]
    for language in PINS:
        lock = sources(language)
        blocks.extend([(lock["repository"] + "#" + lock["commit"]).encode(),
                       regular(ROOT, "crates/analysis/grammars/" + language + "/LICENSE.upstream").read_bytes()])
    return b"\n\n".join(blocks)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("target", choices=TARGETS)
    parser.add_argument("--notices", action="store_true", help="only the existing in-tree license texts")
    args = parser.parse_args()
    sys.stdout.buffer.write(existing_notices() if args.notices else encode(inventory(args.target)))
