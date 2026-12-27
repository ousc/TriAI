"""Inspect the isolated runner and its actual path dependencies before building."""
import argparse
from pathlib import Path
from locks import ROOT, PINS, check_runner, digest, regular, require, sources, tomllib


def clean_tree(path, lock):
    require(path.is_dir() and not path.is_symlink(), "expected a clean source directory")
    expected = lock["sha256"]
    for name, checksum in expected.items():
        require(digest(regular(path, name)) == checksum, "changed source: " + name)
    for entry in path.rglob("*"):
        require(not entry.is_symlink(), "source link")
        require(entry.is_dir() or entry.relative_to(path).as_posix() in expected,
                "unexpected grammar build input")


def verify(runner):
    require(not runner.is_symlink() and runner.is_dir(), "expected an isolated runner")
    manifest = tomllib.loads(regular(runner, "Cargo.toml").read_text(encoding="utf-8"))
    check_runner(regular(runner, "Cargo.lock"))
    require(not any(k in manifest for k in ("patch", "replace", "target")),
            "runner must not override the verified packages")
    bins = [b for b in manifest.get("bin", []) if b.get("name") == "probe"]
    require(len(bins) == 1 and (runner / bins[0]["path"]).resolve(strict=True)
            == Path(__file__).resolve().with_name("probe.rs"), "unexpected parser entry")
    dependencies = manifest["dependencies"]
    for name in ("triai-analysis", "tree-sitter-cangjie", "tree-sitter-arkts"):
        spec = dependencies[name]
        require(isinstance(spec, dict) and set(spec) <= {"path", "version"} and "path" in spec,
                "expected a direct local dependency: " + name)
        path = runner / spec["path"]
        if name == "triai-analysis":
            require(path.resolve(strict=True) == ROOT, "wrong analysis workspace")
        else:
            language = name[len("tree-sitter-"):]
            require(language in PINS, "unknown grammar")
            clean_tree(path, sources(language))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("runner", type=Path)
    verify(parser.parse_args().runner)
