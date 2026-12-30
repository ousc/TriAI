"""Reopen an unsigned triAI verification build. No installation or release.

The input is a trusted local-grammar prefix from tools/dev/linux_desktop.py.
Only the optional reviewed type-2 runtime may become an AppImage launcher.
Keep all outputs private; this tool has no approval or publication mode.
"""
import argparse
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[2]
sys.path[:0] = [str(HERE), str(HERE.parent), str(ROOT / "tools/dev")]
from host_checks import ENV, baseline, cli, runtime_requirements, validate_libs
from host_package import appimage
from linux.product_entry import install_entry
from linux.product_package import _image, tree_inventory
from linux_desktop import (AGENT_FILES, COMPLETE_PROGRAMS, GRAMMAR, ICON, TARGET,
                           copy_file, directory, require, static)
from pair_preflight import preflight
from resources import regular
from resources.inventory import encode, existing_notices, inventory
from verify_artifacts import check_commit, digest, unique_object

PACKAGE = "triai-private"
GRAMMAR_DIR = Path("lib/triAI/grammar")
PROGRAMS = {Path("bin") / name for name in (*COMPLETE_PROGRAMS, "triai-desktop")}
ELF = PROGRAMS | {GRAMMAR_DIR / "probe"}


def read(path):
    return json.loads(path.read_bytes(), object_pairs_hook=unique_object)


def write(path, data):
    with path.open("xb") as out:
        out.write(data)
        os.fchmod(out.fileno(), 0o644)


def licenses(folder, review):
    folder.mkdir(parents=True)
    write(folder / "copyright", existing_notices())
    upstream = HERE.parent / "resources/sources"
    for name in ("lbug", "ladybug", "tree-sitter"):
        notice = regular(upstream, "upstream/" + name + ".LICENSE")
        info = read(upstream / "upstream.json")[name]
        require(digest(notice) == info["sha256"], "upstream license changed: " + name)
        write(folder / (name + ".LICENSE"), notice.read_bytes())
    if review is None:
        return {"status": "pending", "scope": "in-tree-only"}
    review = directory(review)
    record = read(regular(review, "review.json"))
    require(record["schema"] == "triai-resource-review/1" and record["target"] == TARGET
            and record["status"] == "pending", "wrong review target or status")
    for name in ("inputs.json", "third-party.txt", "grammar-notice.txt", "project-notices.txt"):
        source = regular(review, name)
        require(digest(source) == record["files"][name], "review file changed: " + name)
        if name == "inputs.json":
            require(source.read_bytes() == encode(inventory(TARGET)), "inventory mismatch")
        else:
            write(folder / name, source.read_bytes())
            require(digest(folder / name) == record["files"][name], "license copy changed")
    return {"status": "pending", "scope": "review-materials", "review": digest(review / "review.json")}


def distribution_notices(folder, resources, pin, version, grammar_pin):
    from resources import verify_distribution_resources

    assets = resources / "assets"
    entries = read(resources / "resources.json")
    index = verify_distribution_resources(assets, entries, pin, TARGET, version)
    grammar = folder.parents[2] / GRAMMAR_DIR
    require(index["grammar_manifest_sha256"] == grammar_pin
            and digest(assets / "grammar/triai-syntax") == digest(grammar / "probe"),
            "grammar differs from the distribution inventory")
    for name, checksum in index["integrations"].items():
        require(digest(folder.parents[1] / "triai" / name) == checksum, "client integration drift")
    folder.mkdir(parents=True)
    notices = {}
    for name, destination in [("THIRD-PARTY-NOTICES.txt", "copyright"),
                              ("grammar/THIRD-PARTY-NOTICES.txt", "grammar-notice.txt"),
                              ("components.json", "components.json")]:
        source = regular(assets, name)
        write(folder / destination, source.read_bytes())
        notices[destination] = digest(source)
        require(digest(folder / destination) == notices[destination], "notice copy changed")
    write(folder / "resources.json", (resources / "resources.json").read_bytes())
    require(digest(folder / "resources.json") == pin, "resource manifest changed")
    return dict(manifest=pin, files=notices)


def stage(prefix, tree, args, *, distribution=None):
    prefix = directory(prefix)
    expected = ELF | {ICON} | {GRAMMAR_DIR / name for name in GRAMMAR}
    expected |= {Path("share/triai") / name for name in AGENT_FILES}
    dirs = {p for name in expected for p in name.parents if p != Path(".")}
    require({p.relative_to(prefix) for p in prefix.rglob("*")} == dirs | expected,
            "unexpected files: require a fresh local-grammar installation without external models")
    for folder in dirs:
        directory(prefix / folder)
    out = tree / "usr"
    for name in sorted(expected):
        target = out / name
        target.parent.mkdir(parents=True, exist_ok=True)
        checksum = copy_file(prefix / name, target, executable=name in ELF)
        target.chmod(0o755 if name in ELF else 0o644)
        if name in ELF:
            runtime_requirements(target)
            dynamic = subprocess.check_output(["/usr/bin/readelf", "-W", "-d", target], env={}, text=True)
            loaded = subprocess.check_output(["/lib64/ld-linux-x86-64.so.2", "--list", target], env={}, text=True)
            validate_libs(dynamic, loaded, name.name == "triai-desktop")
        if name.is_relative_to("share/triai"):
            require(digest(ROOT / "integrations" / name.relative_to("share/triai")) == checksum,
                    "client integration mismatch")
    grammar = out / GRAMMAR_DIR
    require(digest(grammar / "manifest.json") == args.grammar_sha256
            and digest(grammar / "Cargo.lock") == digest(ROOT / "tools/analysis/runner.lock"),
            "wrong grammar input")
    expected_manifest = static(grammar, TARGET)
    require(encode(read(grammar / "manifest.json")) == encode(expected_manifest), "grammar field types")
    require(not preflight(out / "bin", None, os.environ)["errors"], "service pair rejected")
    install_entry(tree, out / ICON)
    version = read(ROOT / "apps/desktop/src-tauri/tauri.conf.json")["version"]
    require(re.fullmatch(r"[0-9]+\.[0-9]+\.[0-9]+", version), "invalid version")
    docs = out / "share/doc" / ("triai" if distribution else PACKAGE)
    notices = (distribution_notices(docs, *distribution, version, args.grammar_sha256)
               if distribution else licenses(docs, args.review))
    scope = dict(scope="linux-desktop" if distribution else "private-linux-verification",
                 signed=False, redistribute=bool(distribution),
                 version=version, commit=args.commit, grammar=args.grammar_sha256,
                 programs={str(name): digest(out / name) for name in sorted(ELF)},
                 notices=notices)
    write(docs / "scope.json", encode(scope))
    for path in tree.rglob("*"):
        if path.is_dir():
            path.chmod(0o755)
    return scope


def deb(tree, target, extracted, version, *, distribution=False):
    name = "triai" if distribution else PACKAGE
    description = "TriAI desktop" if distribution else "triAI private verification desktop (unsigned)"
    with tempfile.TemporaryDirectory() as work:
        meta = Path(work) / "debian"
        meta.mkdir()
        (meta / "control").write_text(
            f"Source: {name}\nSection: utils\nPriority: optional\nMaintainer: triAI\n\n"
            f"Package: {name}\nArchitecture: amd64\nDescription: {description}\n")
        result = subprocess.check_output(
            ["/usr/bin/dpkg-shlibdeps", "-O", *["-e" + str(tree / "usr" / f) for f in sorted(ELF)]],
            cwd=work, env=ENV, text=True, timeout=180).strip()
    require(result.startswith("shlibs:Depends=") and len(result.splitlines()) == 1, "dependency scan")
    deps = result.partition("=")[2]
    require(all(lib in deps for lib in ("libc6", "libgtk-3-0", "libwebkit2gtk-4.1-0", "libstdc++6")),
            "missing desktop or backend dependencies")
    meta = tree / "DEBIAN"
    meta.mkdir(mode=0o755)
    meta.chmod(0o755)
    fields = {"Package": name, "Version": version, "Architecture": "amd64",
              "Maintainer": "triAI", "Depends": deps + ", git", "Section": "devel",
              "Description": description}
    write(meta / "control", "".join(f"{k}: {v}\n" for k, v in fields.items()).encode())
    subprocess.run(["dpkg-deb", "--root-owner-group", "-Zxz", "-z3", "--build", tree, target], check=True)
    for field, expected in fields.items():
        require(subprocess.check_output(["dpkg-deb", "-f", target, field],
                                        text=True).strip() == expected, "control: " + field)
    subprocess.run(["dpkg-deb", "-x", target, extracted], check=True)
    (meta / "control").unlink()
    meta.rmdir()


def accept(tree, expected, scope, image):
    require(tree_inventory(tree, runtime_extract=image) == expected, "installer payload or modes changed")
    root = tree / "usr/bin"
    cli([tree / "AppRun", "--cli"] if image else [root / "triai"],
        scope, ROOT / "fixtures/packages/minimal.json")
    fixtures = ROOT / "fixtures/languages"
    subprocess.run([sys.executable, "-IB", fixtures / "check.py"], check=True)
    for name, expected_ranges in read(fixtures / "ranges.json").items():
        source = regular(fixtures, name).read_bytes()
        result = subprocess.check_output(
            [root / "triai-analyzer", "--parse", name.partition("/")[0],
             "--bundle", tree / "usr" / GRAMMAR_DIR, "--sha256", scope["grammar"]],
            input=source, env=ENV, timeout=35, cwd="/")
        wanted = [f"{'declaration' if role == 'caller' else role}\t{span[0]}\t{span[1]}"
                  for role, span in expected_ranges.items() if role != "bytes"]
        require(sorted(result.decode().splitlines()) == sorted(wanted), "wrong installed spans: " + name)
    subprocess.run([sys.executable, "-IB", ROOT / "tools/ci/service_pair.py", root],
                   check=True, timeout=180)
    with tempfile.TemporaryDirectory() as home:
        command = ["/usr/bin/dbus-run-session", "--", "/usr/bin/xvfb-run", "-a",
                   sys.executable, "-IB", HERE / "check_window.py",
                   tree / "AppRun" if image else root / "triai-desktop"]
        env = dict(ENV, HOME=home, GDK_BACKEND="x11", LIBGL_ALWAYS_SOFTWARE="1")
        subprocess.run(command, check=True, timeout=65, env=env)
    require(tree_inventory(tree, runtime_extract=image) == expected, "installed client changed its payload")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("prefix", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--commit", required=True)
    parser.add_argument("--grammar-sha256", required=True)
    parser.add_argument("--review", type=Path)
    parser.add_argument("--runtime", type=Path)
    parser.add_argument("--runtime-sha256")
    args = parser.parse_args()
    require(os.geteuid() != 0, "use the unprivileged build account")
    check_commit(args.commit)
    if os.environ.get("GITHUB_ACTIONS"):
        require(os.environ.get("GITHUB_REF", "").startswith("refs/heads/verification/triai-")
                and os.environ.get("GITHUB_EVENT_NAME") == "push"
                and args.commit == os.environ.get("GITHUB_SHA") and args.review,
                "verification branch and review inputs required")
    require((args.runtime is None) == (args.runtime_sha256 is None), "supply runtime and approved SHA-256")
    if args.runtime:
        require(re.fullmatch("[a-f0-9]{64}", args.runtime_sha256)
                and not args.runtime.is_symlink() and digest(args.runtime) == args.runtime_sha256,
                "wrong type-2 runtime")
    report = baseline()
    output = directory(args.output.parent) / args.output.name
    require(not os.path.lexists(output) and not output.is_relative_to(args.prefix.absolute()),
            "choose a new output directory outside the installation")
    with tempfile.TemporaryDirectory(dir=output.parent) as tmp:
        work = Path(tmp)
        tree = work / "payload"
        scope = stage(args.prefix, tree, args)
        expected = tree_inventory(tree)
        result = work / "result"
        result.mkdir(mode=0o700)
        package = result / "triAI-private-amd64.deb"
        deb(tree, package, work / "deb", scope["version"])
        accept(work / "deb", expected, scope, False)
        if args.runtime:
            image = result / "triAI-private-x86_64.AppImage"
            extracted = work / "squashfs-root"
            appimage(tree, image, extracted, tree / "usr/share/icons/hicolor/256x256/apps/triai.png",
                     tree / "usr/share/applications/triai.desktop", args.runtime, args.runtime_sha256)
            require(tree_inventory(tree / "usr") == tree_inventory(work / "deb/usr"), "AppDir drift")
            # Check actual SquashFS modes separately. The pinned runtime creates
            # private directories when unpacking via --appimage-extract.
            archive = work / "archive"
            _image(image, archive)
            original = tree_inventory(tree)
            require(tree_inventory(archive) == original, "SquashFS payload or modes changed")
            runtime_tree = {k: (0o700, None) if v[1] is None else v for k, v in original.items()}
            accept(extracted, runtime_tree, scope, True)
            report["runtime_sha256"] = args.runtime_sha256
        report.update(scope, packages={p.name: digest(p) for p in sorted(result.iterdir())})
        write(result / "receipt.json", encode(report))
        output.mkdir(mode=0o700)
        for path in sorted(result.iterdir()):
            path.rename(output / path.name)
    print(output / "receipt.json")


if __name__ == "__main__":
    main()
