"""Build fresh, lock-bound distribution resources without importing validation packages."""
import argparse
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile

from inventory import ROOT, TARGETS, digest, encode, load, regular, require
from locks import PINS, static
from npm_archives import check_inclusion
from prepare_review import prepare, read, unpack
from resources import static_ssl, verify_distribution_resources

LOCK = "a89853a19945050e6a9f1c2fd9f77b3c4258e8b410b3a28ea12976c6ed79c9da"
EXTRA = {
    "LobeHub / client icons": "apps/desktop/src/ui/clients/LICENSE",
    "Repository catalog": "apps/desktop/src-tauri/src/setup/pulls/LICENSE",
    "Markit 875b2cad (including codehl, mathtex, mermaid4cj) / "
    "https://gitcode.com/Cangjie-TPC/markit/blob/875b2cad2315d49ccd908081b4d62dfe4f657729/LICENSE":
        "LICENSE",
    "VS Code grammar assets / https://github.com/microsoft/vscode/blob/"
    "19d8695c7850ce9de247e151530a3effdb22649f/LICENSE.txt": "tools/release/resources/sources/vscode.LICENSE",
    "is-mobile 5.0.0 / npm package/README.md / License": "tools/release/resources/sources/is-mobile.LICENSE",
    "mermaid4cj / CSS Color 4 and MIT adaptations": "tools/release/resources/sources/mermaid4cj.LICENSE",
    "SeaJson 1.5.0 / seajson/LICENSE (Markit WebAssembly)": "tools/release/resources/sources/seajson.LICENSE",
    "tree-sitter-ql": "apps/desktop/src/pages/documents/grammars/QL.LICENSE",
}

EXTRA_PINS = {
    "tools/release/resources/sources/seajson.LICENSE":
        "d3a42136e6ccff77da20a68c13cdef984730d6cea238cf2260d6e4205d954c30",
    "tools/release/resources/sources/mermaid4cj.LICENSE":
        "b8e5da2a75b11500469e12ab86c2ecdf5e39d33d9d85a5d37a71ef2a1a68cff8",
    "LICENSE": "c71d239df91726fc519c6eb72d318ec65820627232b2f796219e87dcf35d0ab4",
    "tools/release/resources/sources/vscode.LICENSE":
        "9480271317925265e806a9a196aaa33410a962fa9d4d1e248a4a5187bc8c9df9",
    "tools/release/resources/sources/is-mobile.LICENSE":
        "a1bd5deadb6a06dd74efa852c1b8b23f63b67f2214fbe9c8bd591da51da69268",
}


def assemble(target, sealed, review, report, out):
    manifest = static(sealed, target)
    require(manifest["cargo_lock"] == LOCK and report["target"] == target
            and report == load(review / "review.json"), "unexpected resource inputs")
    for name, checksum in report["files"].items():
        require(digest(regular(review, name)) == checksum, "changed input: " + name)
    index = load(review / "inputs.json")
    require(index["target"] == target and report["files"]["runner.lock"] == LOCK,
            "runner or platform mismatch")
    if target in static_ssl.TARGETS:
        require(index.get("static_openssl") and "openssl.LICENSE" in report["files"],
                "missing static OpenSSL provenance")
    cargo = unpack(read(review, "cargo.json", limit=64 * 1024 * 1024))
    require(cargo["summary"]["with_errors"] == 0, "invalid Cargo archives")
    third_party = read(review, "third-party.txt", limit=512 * 1024 * 1024)
    check_inclusion(review, third_party)
    notices = [read(review, "project-notices.txt"), third_party]
    supplemental = {}
    for label, name in EXTRA.items():
        text = read(ROOT, name, EXTRA_PINS.get(name))
        supplemental[label] = digest(regular(ROOT, name))
        notices.extend([label.encode(), text])
    index["additional_notices"] = supplemental
    index.update(grammar_manifest_sha256=digest(sealed / "manifest.json"),
                 runner_lock_sha256=LOCK, license_inputs_sha256=digest(review / "review.json"),
                 archive_notices=load(review / "archive-notices.json"),
                 upstream_sha256=report["files"]["upstream.json"])
    assets = out / "assets"
    (assets / "grammar").mkdir(parents=True)
    syntax = "grammar/triai-syntax" + (".exe" if target.endswith("msvc") else "")
    notice = "grammar/THIRD-PARTY-NOTICES.txt"
    main_notice = "THIRD-PARTY-NOTICES.txt"
    shutil.copy2(sealed / manifest["binary"], assets / syntax)
    shutil.copyfile(review / "grammar-notice.txt", assets / notice)
    require(digest(assets / syntax) == manifest["sha256"]
            and digest(assets / notice) == report["files"]["grammar-notice.txt"],
            "parser or notice changed")
    (assets / main_notice).write_bytes(b"\n\n".join(notices))
    (assets / "components.json").write_bytes(encode(index))

    def entry(path, kind, source, version, license_file):
        return dict(path=path, kind=kind, source=source, version=version, sha256=digest(assets / path),
                    license=license_file, license_sha256=digest(assets / license_file), redistribute=True)

    rows = [
        entry(syntax, "grammar", " ".join(f"{p[0]}#{p[1]}" for p in PINS.values()),
              " + ".join(f"{name}@{p[2]}" for name, p in PINS.items()), notice),
        entry("components.json", "runtime", "TriAI and locked dependencies", index["version"], main_notice),
    ]
    if target != "x86_64-unknown-linux-gnu":
        for name in sorted(index["integrations"]):
            path = "integrations/" + name
            (assets / path).parent.mkdir(exist_ok=True, parents=True)
            shutil.copyfile(regular(ROOT, path), assets / path)
            rows.append(entry(path, "runtime", "TriAI repository/" + path, index["version"], main_notice))
    path = out / "resources.json"
    path.write_bytes(json.dumps(rows, sort_keys=True).encode("utf-8"))
    pin = digest(path)
    verify_distribution_resources(assets, rows, pin, target, index["version"])
    return pin


def collect(target, base, review, openssl_root, openssl_license):
    frontend = base / "installed"
    npm = base / "npm"
    scripts = ROOT / "tools/release/resources"
    subprocess.run(["node", scripts / "frontend_notices.cjs", "--output", frontend],
                   cwd=ROOT, stdout=sys.stderr, check=True)
    for attempt in range(3):
        fetched = subprocess.run([sys.executable, "-B", scripts / "fetch_npm.py", npm],
                                 stdout=sys.stderr, cwd=ROOT)
        if not fetched.returncode:
            break
    fetched.check_returncode()
    cargo = Path(os.environ.get("CARGO_HOME", Path.home() / ".cargo"))
    return prepare(target, review, cargo=[cargo], frontend=frontend, npm_cache=npm,
                   runner_lock=ROOT / "tools/analysis/runner.lock",
                   openssl_root=openssl_root, openssl_license=openssl_license)


def generate(target, cj, ark, destination, *, sealed_out=None, review_out=None,
             openssl_root=None, openssl_license=None):
    outputs = [p.resolve() for p in (destination, sealed_out, review_out) if p is not None]
    for i, path in enumerate(outputs):
        require(not path.exists() and not path.is_relative_to(ROOT)
                and not any(path.is_relative_to(other) or other.is_relative_to(path)
                            for other in outputs[:i]), "use separate new paths outside the checkout")
    for path in (destination, sealed_out, review_out):
        if path is not None:
            require(not path.is_symlink(), "redirected output")
            path.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=destination.parent) as temporary:
        base = Path(temporary)
        sealed = base / "sealed"
        review = base / "review"
        output = base / "resources"
        subprocess.run([sys.executable, "-B", Path(__file__).with_name("seal.py"),
                        target, cj, ark, ROOT / "tools/analysis", sealed, "--review-lock", LOCK],
                       check=True, stdout=sys.stderr)
        report = collect(target, base, review, openssl_root, openssl_license)
        for message in report["gaps"]:
            print(message, file=sys.stderr)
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
    print(generate(**vars(parser.parse_args())))
