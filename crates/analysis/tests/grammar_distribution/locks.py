"""Independent grammar admission policy. Never run downloaded source files."""
from pathlib import Path
import sys
try:
    import tomllib
except ModuleNotFoundError:
    import tomli as tomllib

ROOT = Path(__file__).resolve().parents[2]
REPO = ROOT.parents[1]
sys.path.insert(0, str(REPO / "tools" / "release"))
from build_identity import load
from resources import regular, require
from stage_bundle import PLATFORMS, binary
from verify_artifacts import digest

TARGETS = {
    "x86_64-unknown-linux-gnu": "linux x86_64",
    "x86_64-pc-windows-msvc": "windows x86_64",
    "aarch64-apple-darwin": "macos aarch64",
    "x86_64-apple-darwin": "macos x86_64",
}
require(set(PLATFORMS) == set(TARGETS), "desktop and grammar targets disagree")
PINS = {
    "cangjie": ("https://github.com/jstzwj/tree-sitter-cangjie.git",
                "5d873a1e3ec88fad82ef84ae8f9e06b0406b5d1f", "0.0.2",
                "a90cc2fff92b31aa8738096af8cae735e85224461f3254b26f955502ec177916"),
    "arkts": ("https://github.com/harmony-contrib/tree-sitter-arkts.git",
              "9a97c1e6ac93bc07732c15050a0e560bc63c8d78", "0.3.0",
              "048e4dcb7a71fb725495ebb3e7052d0e76dcb6705b828af8b9b461df10bcd8ca"),
}
RUNTIME = {
    "tree-sitter": ("0.25.10", "78f873475d258561b06f1c595d93308a7ed124d9977cb26b148c2084a4a3cc87"),
    "tree-sitter-language": ("0.1.7", "009994f150cc0cd50ff54917d5bc8bffe8cad10ca10d81c34da2ec421ae61782"),
}


def sources(language):
    folder = ROOT / "grammars" / language
    lock = load(folder / "source.json")
    repo, commit, version, license_hash = PINS[language]
    require((lock["repository"], lock["commit"], lock["version"]) == (repo, commit, version),
            "unexpected grammar origin or revision")
    require(lock["abi"] == 14 and lock["license"] == "MIT", "unexpected ABI or license")
    require(lock["sha256"]["LICENSE"] == digest(regular(folder, "LICENSE.upstream")) == license_hash,
            "unverified grammar license")
    needed = {"bindings/rust/lib.rs", "bindings/rust/build.rs", "src/parser.c",
              "src/scanner.c", "src/tree_sitter/parser.h", "Cargo.toml"}
    if language == "arkts":
        needed.add("common/scanner.h")
    require(needed <= lock["sha256"].keys(), "incomplete source inventory")
    return lock


def check_runner(path):
    packages = tomllib.loads(path.read_text(encoding="utf-8"))["package"]

    def unique(name):
        matches = [p for p in packages if p["name"] == name]
        require(len(matches) == 1, "missing or duplicate dependency: " + name)
        return matches[0]

    for name, (version, checksum) in RUNTIME.items():
        entry = unique(name)
        require(entry.get("source") == "registry+https://github.com/rust-lang/crates.io-index"
                and entry.get("checksum") == checksum and entry["version"] == version,
                "runtime dependency drift: " + name)
    for language in PINS:
        entry = unique("tree-sitter-" + language)
        require(entry["version"] == PINS[language][2] and "source" not in entry
                and "checksum" not in entry and set(entry["dependencies"]) == {"cc", "tree-sitter-language"},
                "expected a verified local grammar: " + language)


def describe(folder, target):
    require(target in TARGETS and folder.is_dir() and not folder.is_symlink(), "invalid target or bundle")
    filename = "probe.exe" if target.endswith("msvc") else "probe"
    executable = regular(folder, filename)
    binary(executable, target)
    cargo = regular(folder, "Cargo.lock")
    check_runner(cargo)
    grammars = {}
    for language in PINS:
        lock = sources(language)
        require(digest(regular(folder, language + ".LICENSE")) == PINS[language][3], "notice drift")
        grammars[language] = lock
    return {"schema": "triai-grammar/2", "target": target, "runtime": {
                k: {"version": v, "checksum": h} for k, (v, h) in RUNTIME.items()},
            "grammar": grammars, "binary": filename, "sha256": digest(executable),
            "size": executable.stat().st_size, "cargo_lock": digest(cargo)}


def static(folder, target):
    expected = describe(folder, target)
    require({p.name for p in folder.iterdir()} ==
            {"manifest.json", "Cargo.lock", "arkts.LICENSE", "cangjie.LICENSE", expected["binary"]},
            "missing or unlisted files")
    observed = load(regular(folder, "manifest.json"))
    require(observed == expected, "unexpected target, runtime, source or artifact")
    return expected
