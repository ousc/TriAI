"""Build and inspect only this checkout's native CLI and analyzer on hosted runners.

The temporary installation is discarded. Neither client contacts a workspace
or starts a service during its version check. No installer or approval is made.
"""
import argparse
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile

sys.path.insert(0, str(Path(__file__).resolve().parent))
from build_identity import load
from resources import require
from stage_bundle import _stage_snapshot, binary
from verify_artifacts import check_commit, digest, snapshot
from windows import imports


REPO = Path(__file__).resolve().parents[2]
TARGETS = ("aarch64-apple-darwin", "x86_64-apple-darwin", imports.TARGET)
CLIENTS = {"triai": "triai-cli", "triai-analyzer": "triai-analysis"}


def checkout(commit):
    head = subprocess.check_output(["git", "rev-parse", "--verify", "HEAD"],
                                   cwd=REPO, text=True, timeout=30).strip()
    require(head == commit, "expected runner checkout")
    subprocess.run(["git", "diff", "--quiet", "HEAD", "--"], cwd=REPO, check=True, timeout=60)
    return digest(REPO / "Cargo.lock")


def runtime(target):
    if target == imports.TARGET:
        # Verify native (not emulated) x64 and the system LLVM location.
        _, _, env = imports._tools()
    else:
        from macos.assemble import _native
        _native(target)
        env = {"LC_ALL": "C", "PATH": "/usr/bin:/bin"}
    rust = subprocess.check_output(["rustc", "-vV"], cwd=REPO, text=True, timeout=60)
    require("host: " + target in rust.splitlines(), "unexpected Rust host")
    return env


def inspect(path, target):
    binary(path, target)
    if target == imports.TARGET:
        return imports.verify(path)
    from macos.host_preflight import inspect_image, resolve_images
    report = inspect_image(path, target, 14 << 16)
    require(report["kind"] == "executable" and not report["rpaths"]
            and "/usr/lib/libSystem.B.dylib" in report["loads"], "unexpected macOS client linkage")
    resolve_images(path.parent, {path: report})
    return report


def verify(target):
    commit = os.environ.get("GITHUB_SHA")
    check_commit(commit)
    lock = checkout(commit)
    version = load(REPO / "apps/desktop/src-tauri/tauri.conf.json")["version"]
    require(isinstance(version, str) and re.fullmatch(r"[0-9]+\.[0-9]+\.[0-9]+", version),
            "unexpected desktop version")
    run_env = runtime(target)
    build_env = dict(os.environ, TRIAI_COMMIT=commit)
    if target != imports.TARGET:
        build_env["MACOSX_DEPLOYMENT_TARGET"] = "14.0"
    suffix = ".exe" if target == imports.TARGET else ""
    expected = {
        "triai": ("version", f"triAI {version} ({commit})"),
        "triai-analyzer": ("--version", f"triai-analyzer {version}"),
    }
    reports = {}
    with tempfile.TemporaryDirectory(prefix="triai-clients-") as temporary:
        base = Path(temporary).resolve(strict=True)
        require(not base.is_relative_to(REPO), "use a temporary directory outside the checkout")
        cargo, stage = base / "build", base / "clients"
        for name, package in CLIENTS.items():
            subprocess.run(["cargo", "build", "--locked", "--release", "--target", target,
                            "--target-dir", cargo, "-p", package, "--bin", name],
                           cwd=REPO, env=build_env, stdin=subprocess.DEVNULL, stdout=sys.stderr,
                           check=True, timeout=3600)
        stage.mkdir(mode=0o700)
        files = {name + suffix for name in CLIENTS}
        for filename in sorted(files):
            source = cargo / target / "release" / filename
            require(source.resolve(strict=True) == source, "redirected Cargo client")
            before = snapshot(source)
            binary(source, target)
            checksum = digest(source)
            path = stage / filename
            with source.open("rb") as original, path.open("xb") as copy:
                shutil.copyfileobj(original, copy)
            if not suffix:
                path.chmod(0o700)
            require(snapshot(source) == before and digest(path) == checksum, "client changed during copy")
            reports[filename] = inspect(path, target)
            require(reports[filename]["sha256"] == checksum, "client changed during inspection")
        require(len({item["sha256"] for item in reports.values()}) == len(files), "duplicate clients")
        stamps = _stage_snapshot(stage, files)
        for name, (argument, line) in expected.items():
            path = stage / (name + suffix)
            report = reports[path.name]
            require(_stage_snapshot(stage, files) == stamps and digest(path) == report["sha256"],
                    "changed client installation")
            result = subprocess.run([path, argument], cwd=stage, env=run_env, stdin=subprocess.DEVNULL,
                                    capture_output=True, encoding="utf-8", timeout=15, check=True)
            require(result.stdout == line + "\n" and not result.stderr, "wrong version: " + name)
            report["version_output"] = line
        require(_stage_snapshot(stage, files) == stamps
                and all(digest(stage / file) == item["sha256"] for file, item in reports.items()),
                "installation changed during version checks")
    require(checkout(commit) == lock, "changed Cargo lock")
    return dict(scope="temporary-clients-only", target=target, commit=commit, version=version,
                cargo_lock_sha256=lock, clients=reports, release_authorized=False)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__, allow_abbrev=False)
    parser.add_argument("--target", choices=TARGETS, required=True)
    print(json.dumps(verify(parser.parse_args().target), sort_keys=True))
