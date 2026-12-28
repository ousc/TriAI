"""Prepare private, non-distributable native resources. Print the exact build pin."""
import argparse
import json
import os
from pathlib import Path
import re
import shutil
import tempfile

from inventory import ROOT, TARGETS, digest, encode, load, regular, require
from locks import PINS, describe, static
from prepare_review import prepare
from resources import verify_validation_resources
from seal import seal


LOCK = "c80f1af1f0159bf80866b3e49ec47b0a080ee14848cb61f9e5afc0d6adc928ca"


def check_event(local):
    env = os.environ
    if local:
        require("CI" not in env and "GITHUB_ACTIONS" not in env, "local validation only")
    else:
        require(env.get("GITHUB_ACTIONS") == "true" and env.get("GITHUB_EVENT_NAME") == "push"
                and env.get("GITHUB_REF_TYPE") == "branch"
                and re.fullmatch(r"refs/heads/verification/triai-[A-Za-z0-9._-]+",
                                 env.get("GITHUB_REF", "")), "verification branch push required")


def sealed_runner(target, destination, probe, lock):
    # No target process, fixture, signing step or distribution approval.
    require(digest(lock) == LOCK, "unexpected validation runner lock")
    destination.mkdir()
    shutil.copy2(probe, destination / probe.name)
    shutil.copyfile(lock, destination / "Cargo.lock")
    for language in PINS:
        license_file = regular(ROOT, "crates/analysis/grammars/" + language + "/LICENSE.upstream")
        shutil.copyfile(license_file, destination / (language + ".LICENSE"))
    manifest = describe(destination, target)
    (destination / "manifest.json").write_bytes(encode(manifest))
    static(destination, target)


def assemble(target, sealed, review, report, out):
    manifest = static(sealed, target)
    require(manifest["cargo_lock"] == LOCK and report["status"] == "pending"
            and report["target"] == target, "unexpected validation inputs")
    for name, checksum in report["files"].items():
        require(digest(regular(review, name)) == checksum, "review input changed: " + name)
    index = load(review / "inputs.json")
    index.update(validation_only=True, redistribute=False, review=report,
                 grammar_manifest_sha256=digest(sealed / "manifest.json"), runner_lock_sha256=LOCK)
    assets = out / "assets"
    (assets / "grammar").mkdir(parents=True)
    syntax = "grammar/triai-syntax" + (".exe" if target.endswith("msvc") else "")
    notice = "grammar/THIRD-PARTY-NOTICES.txt"
    main_notice = "THIRD-PARTY-NOTICES.txt"
    shutil.copy2(sealed / manifest["binary"], assets / syntax)
    shutil.copyfile(review / "grammar-notice.txt", assets / notice)
    require(digest(assets / syntax) == manifest["sha256"]
            and digest(assets / notice) == report["files"]["grammar-notice.txt"],
            "validation parser or notice changed")
    (assets / main_notice).write_bytes(b"Local validation only. Distribution review pending.\n\n"
        + (review / "project-notices.txt").read_bytes() + b"\n\n" + (review / "third-party.txt").read_bytes())
    (assets / "components.json").write_bytes(encode(index))

    def entry(path, kind, source, version, license_file):
        return dict(path=path, kind=kind, source=source, version=version, sha256=digest(assets / path),
                    license=license_file, license_sha256=digest(assets / license_file), redistribute=False)

    rows = [
        entry(syntax, "grammar", " ".join(f"{p[0]}#{p[1]}" for p in PINS.values()),
              " + ".join(f"{name}@{p[2]}" for name, p in PINS.items()), notice),
        entry("components.json", "runtime", "triAI local validation only", index["version"], main_notice),
    ]
    if target != "x86_64-unknown-linux-gnu":
        for name in sorted(index["integrations"]):
            path = "integrations/" + name
            (assets / path).parent.mkdir(exist_ok=True, parents=True)
            shutil.copyfile(regular(ROOT, path), assets / path)
            rows.append(entry(path, "runtime", "triAI repository/" + path, index["version"], main_notice))
    path = out / "resources.json"
    path.write_bytes(json.dumps(rows, sort_keys=True).encode("utf-8"))
    pin = digest(path)
    verify_validation_resources(assets, rows, pin)
    return pin


def generate(target, cj, ark, destination, *, sealed_out=None, review_out=None, local_validation=False,
             openssl_root=None, openssl_license=None):
    check_event(local_validation)
    outputs = [p.resolve() for p in (destination, sealed_out, review_out) if p is not None]
    for i, path in enumerate(outputs):
        require(not path.exists() and not path.is_relative_to(ROOT)
                and not any(path.is_relative_to(other) or other.is_relative_to(path)
                            for other in outputs[:i]), "use separate new paths outside the checkout")
    for path in (destination, sealed_out, review_out):
        if path is not None:
            require(not path.is_symlink(), "redirected output")
            path.parent.mkdir(parents=True, exist_ok=True)
    runner = ROOT / "tools/analysis"
    with tempfile.TemporaryDirectory(dir=destination.parent) as temporary:
        base = Path(temporary)
        sealed = base / "sealed"
        review = base / "review"
        output = base / "resources"
        seal(target, cj, ark, runner, sealed, review_lock=LOCK, validation_stage=sealed_runner)
        report = prepare(target, review, runner_lock=runner / "runner.lock",
                         openssl_root=openssl_root, openssl_license=openssl_license)
        pin = assemble(target, sealed, review, report, output)
        if sealed_out is not None:
            shutil.copytree(sealed, sealed_out)
            static(sealed_out, target)
        if review_out is not None:
            shutil.copytree(review, review_out)
        output.rename(destination)
        return pin


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("target", choices=TARGETS)
    for name in ("cj", "ark", "destination"):
        parser.add_argument(name, type=Path)
    parser.add_argument("--sealed-out", type=Path)
    parser.add_argument("--review-out", type=Path)
    parser.add_argument("--openssl-root", type=Path)
    parser.add_argument("--openssl-license", type=Path)
    parser.add_argument("--local-validation", action="store_true")
    print(generate(**vars(parser.parse_args())))
