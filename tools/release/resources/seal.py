"""Build and seal the isolated grammar runner from verified Git blobs on a native CI host."""
import argparse
from pathlib import Path
import json
import os
import shutil
import subprocess
import sys
import tempfile

from inventory import DIST, ROOT, TARGETS, approved, digest, regular, require
from export_sources import export
from preflight import verify


def seal(target, cj, ark, review, destination, review_lock=None, *, package_only=False,
         validation_stage=None):
    if package_only:
        require(review_lock is None and os.environ.get("GITHUB_ACTIONS") == "true"
                and os.environ.get("GITHUB_REF_PROTECTED") == "true"
                and os.environ.get("GITHUB_REF_TYPE") == "branch"
                and os.environ.get("GITHUB_EVENT_NAME") in ("workflow_dispatch", "schedule"),
                "package-only requires a protected internal build and approved resources")
    # The first build can only supply bytes for an independent review. The
    # resource generator always requires the complete per-target approval.
    expected_lock = review_lock or approved(review, target)["runner_lock_sha256"]
    require(not destination.exists() and not destination.is_symlink(), "existing grammar bundle")
    destination.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=destination.parent) as tmp:
        runner = Path(tmp).resolve()
        for name, repo in (("cangjie", cj), ("arkts", ark)):
            export(name, repo.resolve(strict=True), runner / name)
        lock = runner / "Cargo.lock"
        shutil.copyfile(regular(review, "runner.lock"), lock)
        require(digest(lock) == expected_lock, "runner lock changed")
        manifest = (runner / "Cargo.toml")
        manifest.write_text(f'''[workspace]
exclude = ["arkts", "cangjie"]
[package]
name = "triai-language-check"
version = "0.1.0"
edition = "2024"
publish = false
[[bin]]
name = "probe"
path = {json.dumps((DIST / "probe.rs").as_posix(), ensure_ascii=False)}
[dependencies]
tree-sitter = "=0.25.10"
tree-sitter-cangjie = {{ path = "cangjie" }}
tree-sitter-arkts = {{ path = "arkts" }}
triai-analysis = {{ path = {json.dumps((ROOT / "crates/analysis").as_posix(), ensure_ascii=False)} }}
''', encoding="utf-8")
        verify(runner)
        subprocess.run(["cargo", "fetch", "--locked", "--target", target], cwd=runner, check=True)
        subprocess.run(["cargo", "build", "--locked", "--offline", "--release", "--bin", "probe",
                        "--target", target, "--target-dir", "build"], cwd=runner, check=True)
        verify(runner)
        require(digest(lock) == expected_lock, "changed runner lock")
        probe = regular(runner, "build/" + target + "/release/probe" + (".exe" if target.endswith("msvc") else ""))
        if validation_stage is not None:
            require(review_lock and not package_only, "validation needs its independent source lock")
            validation_stage(target, destination, probe, lock)
            return
        args = [sys.executable, "-B", DIST / "bundle.py", target, destination, "--seal", probe, lock]
        if package_only:
            args.append("--package-only")
        subprocess.run(args, check=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("target", choices=TARGETS)
    for arg in ("cj", "ark", "review", "destination"):
        parser.add_argument(arg, type=Path)
    parser.add_argument("--review-lock", help="approved runner.lock SHA-256 for a review-only build")
    parser.add_argument("--package-only", action="store_true", help="internal package, no runtime fixtures")
    seal(**vars(parser.parse_args()))
