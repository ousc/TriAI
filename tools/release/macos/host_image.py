"""Build and read back a disposable, non-distributable macOS desktop host DMG.

This checks the current custom-protocol host, its icon, the installation artwork
and six local integration files. It never launches the app, signs, invokes the
release pipeline, or verifies a full installer, service pair or Finder layout.
"""
import argparse
from hashlib import sha256
import json
import os
from pathlib import Path
import plistlib
import shutil
import stat
import subprocess
import sys
import tempfile

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from build_identity import load
from internal_archives import format_header
from macos import backdrop
from macos.assemble import PROJECT, _native
from macos.host_preflight import TARGETS, inspect_app
from macos.image_preflight import hdiutil, mounted
from resources import AGENT_FILES, regular, require
from verify_artifacts import digest, snapshot


APP = Path("triAI.app")
CONTENTS = APP / "Contents"
PROGRAM = CONTENTS / "MacOS/triai-desktop"
ICON = CONTENTS / "Resources/icon.icns"
INTEGRATIONS = CONTENTS / "Resources/staged/assets/integrations"
BACKGROUND = Path(".background") / backdrop.NAME


def plist():
    config = load(PROJECT / "tauri.conf.json")
    require(config["productName"] == "triAI" and config["identifier"] == "com.ousc.triai"
            and "generated/icon.icns" in config["bundle"]["icon"], "unexpected desktop configuration")
    minimum = load(Path(__file__).with_name("bundle.json"))["macOS"]["minimumSystemVersion"]
    return plistlib.dumps({
        "CFBundleName": "triAI",
        "CFBundleDisplayName": "triAI",
        "CFBundleExecutable": PROGRAM.name,
        "CFBundleIdentifier": config["identifier"],
        "CFBundleIconFile": ICON.name,
        "CFBundlePackageType": "APPL",
        "CFBundleShortVersionString": config["version"],
        "CFBundleVersion": config["version"],
        "LSMinimumSystemVersion": minimum,
    })


def stage(tree, inputs):
    tree.mkdir(mode=0o700)
    (tree / "Applications").symlink_to("/Applications")
    hashes = {}
    for relative, source in inputs.items():
        destination = tree / relative
        destination.parent.mkdir(parents=True, exist_ok=True)
        before = snapshot(source)
        require(source.resolve(strict=True) == source and before[2] > 0, "invalid source file")
        # Cargo may share an inode with deps/. Make a private copy, without
        # copying any extended attributes, hooks or executable template modes.
        hashes[relative] = digest(source)
        shutil.copyfile(source, destination, follow_symlinks=False)
        require(snapshot(source) == before and snapshot(destination)[2] == before[2]
                and digest(destination) == hashes[relative], "changed input during copy")
        destination.chmod(0o755 if relative == PROGRAM else 0o644)
    with (tree / ICON).open("rb") as icon:
        require(icon.read(8) == b"icns" + (tree / ICON).stat().st_size.to_bytes(4, "big"),
                "invalid generated icon")
    backdrop.layout()
    for relative, data in ((CONTENTS / "Info.plist", plist()), (BACKGROUND, backdrop.png())):
        destination = tree / relative
        destination.parent.mkdir(parents=True, exist_ok=True)
        destination.write_bytes(data)
        destination.chmod(0o644)
        hashes[relative] = sha256(data).hexdigest()
    return hashes


def inspect_tree(volume, target, hashes):
    require({p.name for p in volume.iterdir() if not p.name.startswith(".")}
            == {APP.name, "Applications"}, "unexpected visible volume contents")
    link = volume / "Applications"
    require(link.is_symlink() and os.readlink(link) == "/Applications", "wrong install link")
    # Walk only the application and artwork, never the install link or volume metadata.
    directories = {parent for name in hashes for parent in name.parents if parent != Path(".")}
    for folder in sorted(directories, key=lambda p: len(p.parts)):
        snapshot(volume / folder, folder=True)
        expected = {p.name for p in directories.union(hashes) if p.parent == folder}
        require({p.name for p in (volume / folder).iterdir()} == expected, "unexpected resource tree")
    for relative, checksum in hashes.items():
        path = volume / relative
        info = path.lstat()
        require(stat.S_ISREG(info.st_mode) and info.st_nlink == 1
                and not info.st_mode & 0o6022 and bool(info.st_mode & 0o111) == (relative == PROGRAM)
                and digest(path) == checksum, "resource or executable changed: " + str(relative))
    report = inspect_app(volume / APP, target, hashes[PROGRAM])
    require(set(report["images"]) == {"MacOS/triai-desktop"}, "unexpected native component")
    return report


def verify(host, target):
    _native(target)
    require(host.is_absolute() and host == PROJECT / "target" / target / "release/triai-desktop"
            and host.resolve(strict=True) == host and host.stat().st_mode & 0o100,
            "expected this checkout's native release host")
    inputs = {PROGRAM: host, ICON: PROJECT / "generated/icon.icns"}
    for name in AGENT_FILES:
        inputs[INTEGRATIONS / name] = regular(PROJECT.parents[2] / "integrations", name)
    stamps = {name: snapshot(path) for name, path in inputs.items()}
    with tempfile.TemporaryDirectory(prefix="triai-host-only-") as tmp:
        root = Path(tmp).resolve(strict=True)
        tree, image = root / "payload", root / "host-only.dmg"
        hashes = stage(tree, inputs)
        original = inspect_tree(tree, target, hashes)
        hdiutil("create", "-srcfolder", str(tree), "-volname", "triAI Host Check",
                "-fs", "HFS+", "-format", "UDZO", str(image))
        before = snapshot(image)
        format_header(image)
        checksum = digest(image)
        # mounted() owns a separate private copy and detaches it before return.
        with mounted(image, checksum) as volume:
            report = inspect_tree(volume, target, hashes)
            require(report == original, "application differs from host input")
        require(snapshot(image) == before and digest(image) == checksum
                and all(snapshot(path) == stamps[name] and digest(path) == hashes[name]
                        for name, path in inputs.items()), "changed host inputs or image")
    return dict(scope="macos-temporary-host-only", distributable=False, release_authorized=False,
                target=target, detached=True, image_sha256=checksum, application=report,
                icon_sha256=hashes[ICON], background_sha256=hashes[BACKGROUND],
                integrations={name: hashes[INTEGRATIONS / name] for name in AGENT_FILES})


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--host", type=Path, required=True)
    parser.add_argument("--target", choices=TARGETS, required=True)
    args = parser.parse_args()
    try:
        result = verify(args.host, args.target)
    except (OSError, KeyError, ValueError, RuntimeError, subprocess.SubprocessError) as error:
        parser.error(str(error))
    print(json.dumps(result, sort_keys=True))
