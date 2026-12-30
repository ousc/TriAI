"""Package an already verified full Linux tree without running its programs."""
from hashlib import sha256
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile

# host_package is also a standalone CI entry point with sibling imports.
# Reuse its launcher and file-copy helper, not its two-program staging tree,
# package identity or executable AppImage extraction step.
_path = sys.path[:]
try:
    sys.path.insert(0, str(Path(__file__).resolve().parent))
    sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
    from .host_package import LAUNCH, copy
    from .product_package import (ENV, GRAMMAR, MODEL_WORKER, PROGRAMS, STAGED, TARGET,
                                  _squashfs_offset, debian_dependencies, tree_inventory)
    from .product_entry import DESKTOP as MENU
    from internal_archives import format_header
    from resources import require, verify_resources
    from build_identity import load
    from stage_bundle import binary
    from verify_artifacts import digest, snapshot, unique_object
finally:
    sys.path[:] = _path

DESKTOP = Path("usr/share/applications/triai.desktop")


def _inventory(usr):
    """No symlinks, hardlinks, special files or unlisted entry points."""
    rows = tree_inventory(usr)
    executables = {name for name, (mode, sha) in rows.items() if sha and mode == 0o755}
    expected = {p.relative_to("usr").as_posix() for p in (*PROGRAMS, GRAMMAR)}
    entries = load(usr / STAGED.relative_to("usr") / "resources.json")
    if any(row["path"] == "model/triai-embed-worker" and row["kind"] == "model"
           and row["redistribute"] is True for row in entries):
        expected.add(MODEL_WORKER.relative_to("usr").as_posix())
    require(executables == expected,
            "missing or extra product executables")
    require(len({rows[name][1] for name in executables}) == len(executables), "reused product program")
    for name in executables:
        binary(usr / name, TARGET)
    require((usr.parent / DESKTOP).read_bytes() == MENU.encode(), "wrong desktop entry")
    return rows


def _deb(tree, work, out, version):
    deps = debian_dependencies(tree)
    control = tree / "DEBIAN/control"
    control.parent.mkdir()
    control.parent.chmod(0o755)
    control.write_text(f"Package: triai\nVersion: {version}\nArchitecture: amd64\n"
                       f"Maintainer: TriAI\nDepends: {deps}\nDescription: TriAI desktop and local service\n")
    control.chmod(0o644)
    subprocess.run(["/usr/bin/dpkg-deb", "--root-owner-group", "--build", tree, out],
                   check=True, env=ENV, timeout=600)
    format_header(out)
    control.unlink()
    control.parent.rmdir()


def _appimage(tree, work, out, runtime, checksum):
    icons = list(tree.glob("usr/share/icons/hicolor/*/apps/triai.png"))
    require(len(icons) == 1, "expected one triAI application icon")
    icon = icons[0]
    desktop = tree / DESKTOP
    for entry in (desktop, icon):
        copy(entry, tree / entry.name, 0o644)
    copy(icon, tree / ".DirIcon", 0o644)
    (tree / "AppRun").write_text(LAUNCH, encoding="utf-8")
    (tree / "AppRun").chmod(0o755)
    require((tree / "AppRun").read_bytes() == LAUNCH.encode()
            and LAUNCH.rstrip().splitlines()[-1] == 'exec "$here/usr/bin/triai-desktop" "$@"',
            "unexpected AppRun entry")
    payload = work / "payload.squashfs"
    subprocess.run(["/usr/bin/mksquashfs", tree, payload, "-noappend", "-all-root", "-no-xattrs",
                    "-no-progress", "-processors", "2", "-comp", "gzip"],
                   check=True, env=ENV, timeout=600)
    before = snapshot(runtime)
    actual = sha256()
    with out.open("xb") as target:
        with runtime.open("rb") as src:
            for chunk in iter(lambda: src.read(1024 * 1024), b""):
                actual.update(chunk)
                target.write(chunk)
        require(actual.hexdigest() == checksum and snapshot(runtime) == before,
                "type-2 runtime changed during copy")
        with payload.open("rb") as src:
            shutil.copyfileobj(src, target)
    out.chmod(0o755)
    format_header(out)
    require(_squashfs_offset(out) == before[2], "unexpected type-2 runtime boundary")


def build_archives(tree, output, version, runtime, runtime_sha256):
    """Return both unsigned archives. The caller reopens each with verify_package."""
    require(os.geteuid() != 0 and re.fullmatch(r"[0-9]+\.[0-9]+\.[0-9]+", version),
            "unprivileged Linux product build with a fixed version required")
    require(runtime and re.fullmatch(r"[a-f0-9]{64}", runtime_sha256 or ""),
            "missing trusted type-2 runtime")
    tree, output, runtime = (Path(p).absolute() for p in (tree, output, runtime))
    for path in (tree, output, runtime):
        require(path.resolve(strict=True) == path, "redirected input or output")
    snapshot(tree, folder=True)
    snapshot(output, folder=True)
    require(not any(output.iterdir()) and not output.is_relative_to(tree)
            and {p.name for p in tree.iterdir()} == {"usr"}, "unexpected product layout")
    stamp = snapshot(runtime)
    require(runtime.stat().st_nlink == 1 and digest(runtime) == runtime_sha256
            and snapshot(runtime) == stamp, "unapproved type-2 runtime")
    with runtime.open("rb") as src:
        header = src.read(64)
    require(len(header) == 64 and header[:6] == b"\x7fELF\x02\x01"
            and header[8:11] == b"AI\x02" and header[18:20] == b"\x3e\x00",
            "expected Linux x86_64 type-2 runtime")
    original = _inventory(tree / "usr")
    entries = load(tree / STAGED / "resources.json")
    verify_resources(tree / STAGED / "assets", entries)
    require(any(item["kind"] == "runtime" and item["path"] == "components.json"
                for item in entries), "missing reviewed component list")
    components = tree / STAGED / "assets/components.json"
    require(snapshot(components)[2] <= 16 * 1024 * 1024, "component list too large")
    tools = json.loads(components.read_bytes(), object_pairs_hook=unique_object)["tools"]
    require([item["sha256"] for item in tools if item["name"] == "appimage-runtime"]
            == [runtime_sha256], "runtime differs from licensed component")
    require(any(item["kind"] == "grammar" and item["path"] == "grammar/triai-syntax"
                for item in entries), "missing approved grammar")
    packages = {suffix: output / f"triai-{version}-x86_64{suffix}" for suffix in (".deb", ".AppImage")}
    with tempfile.TemporaryDirectory(dir=output) as temp:
        work = Path(temp)
        stage = work / "tree"
        stage.mkdir()
        stage.chmod(0o755)
        shutil.copytree(tree / "usr", stage / "usr", symlinks=True, copy_function=shutil.copy)
        require(_inventory(stage / "usr") == original, "changed product copy")
        _deb(stage, work, work / packages[".deb"].name, version)
        _appimage(stage, work, work / packages[".AppImage"].name, runtime, runtime_sha256)
        require(_inventory(stage / "usr") == original == _inventory(tree / "usr"),
                "product inputs changed while packaging")
        for destination in packages.values():
            source = work / destination.name
            os.link(source, destination, follow_symlinks=False)
            source.unlink()
    return packages
