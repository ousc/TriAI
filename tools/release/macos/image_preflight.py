"""Inspect a local DMG's installed programs, assets and licenses without launching it."""
import argparse
from contextlib import contextmanager
import json
import os
from pathlib import Path
import plistlib
import re
import shutil
import signal
import stat
import subprocess
import sys
import tempfile
import time

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from build_identity import load
from internal_archives import format_header, require
from macos.host_preflight import TARGETS, UniquePlist, inspect_app
from macos.placement import verify as verify_placement
from resources import integration_index, verify_agent_assets, verify_resources
from stage_bundle import COMPLETE_PROGRAMS
from verify_artifacts import digest, snapshot

SIDECARS = frozenset(COMPLETE_PROGRAMS)
HDIUTIL = "/usr/bin/hdiutil"


def hdiutil(*arguments):
    return subprocess.run(
        [HDIUTIL, *arguments], stdin=subprocess.DEVNULL, stdout=subprocess.PIPE,
        stderr=subprocess.PIPE, check=True, timeout=180, cwd="/", start_new_session=True,
        env={"PATH": "/usr/bin:/bin:/usr/sbin:/sbin", "LC_ALL": "C"},
    ).stdout


def devices(image):
    info = plistlib.loads(hdiutil("info", "-plist"), dict_type=UniquePlist)
    found = []
    for entry in info["images"]:
        if entry.get("image-path") == str(image):
            found.extend(entry["system-entities"])
    return found


def detach(point, image):
    # A fresh private mountpoint is our cleanup handle even when attach failed
    # after mounting, timed out or returned an unreadable property list.
    for delay in (0, 0.25, 1):
        time.sleep(delay)
        try:
            if point.is_mount():
                hdiutil("detach", str(point))
            # A failed attach may have created a device but no filesystem.
            # Only detach a device identified by this run's private copy.
            remaining = devices(image)
            if remaining:
                device = remaining[0]["dev-entry"]
                require(re.fullmatch(r"/dev/disk[0-9]+(?:s[0-9]+)*", device),
                        "unexpected private DMG device")
                hdiutil("detach", device)
            if not point.is_mount() and not devices(image):
                return
        except (subprocess.CalledProcessError, subprocess.TimeoutExpired):
            continue
    require(not point.is_mount() and not devices(image),
            "cannot detach private DMG mount: " + str(point))


@contextmanager
def mounted(source, checksum):
    # Never recursively delete a path which may still be a live mount.
    base = Path(tempfile.mkdtemp(prefix="triai-inspect-")).resolve(strict=True)
    point = base / "volume"
    image = base / "candidate.dmg"
    pending = []
    handlers = {}
    detached = True
    try:
        for sig in (signal.SIGINT, signal.SIGTERM, signal.SIGHUP):
            handlers[sig] = signal.signal(sig, lambda number, frame: pending.append(number))
        point.mkdir(mode=0o700)
        with source.open("rb") as src, image.open("xb") as dst:
            shutil.copyfileobj(src, dst, 1024 * 1024)
        image.chmod(0o400)
        require(digest(image) == checksum, "image changed while staging")
        if pending:
            raise InterruptedError("inspection interrupted")
        try:
            detached = False
            raw = hdiutil("attach", "-readonly", "-nobrowse", "-noautoopen",
                          "-noautoopenro", "-noautoopenrw", "-noidme", "-plist",
                          "-mountpoint", str(point), str(image))
            data = plistlib.loads(raw, dict_type=UniquePlist)
            volumes = [item for item in data["system-entities"] if item.get("mount-point")]
            require(len(volumes) == 1 and Path(volumes[0]["mount-point"]) == point
                    and point.is_mount() and not point.is_symlink(), "unexpected mount location")
            device = volumes[0]["dev-entry"]
            require(re.fullmatch(r"/dev/disk[0-9]+(?:s[0-9]+)*", device)
                    and any(e.get("dev-entry") == device and e.get("mount-point") == str(point)
                            for e in devices(image)), "wrong mounted device")
            require(os.statvfs(point).f_flag & os.ST_RDONLY, "writable DMG mount")
            if pending:
                raise InterruptedError("inspection interrupted")
            yield point
        finally:
            detach(point, image)
            detached = True
    finally:
        for sig, handler in handlers.items():
            signal.signal(sig, handler)
        if detached and not point.is_mount():
            image.unlink(missing_ok=True)
            if point.exists():
                point.rmdir()
            base.rmdir()
    if pending:
        raise InterruptedError("inspection interrupted")


def installed_resources(contents, resources):
    # Tauri's array-form resources preserve the relative path from src-tauri.
    root = contents / "Resources"
    staged = root / "staged"
    assets = staged / "assets"
    manifest = staged / "resources.json"
    for directory in (root, staged, assets):
        snapshot(directory, folder=True)
        require(directory in directory.parent.iterdir(), "incorrect resource directory case")
    require(set(staged.iterdir()) == {assets, manifest}, "unexpected staged installation")
    expected = json.dumps(resources, sort_keys=True).encode("utf-8")
    require(snapshot(manifest)[2] == len(expected) and manifest.read_bytes() == expected,
            "installed manifest differs from approved inventory")
    status = verify_resources(assets, resources)
    verify_agent_assets(assets, resources)
    licenses = {item["license"] for item in resources}
    listed = {item["path"] for item in resources} | licenses
    require({p.relative_to(assets).as_posix() for p in assets.rglob("*") if p.is_file()} == listed,
            "installed resource names differ from approved inventory")
    return dict(manifest=manifest.relative_to(contents).as_posix(), sha256=digest(manifest),
                assets=len(resources), licenses=len(licenses), model=status)


SYNTAX = "grammar/triai-syntax"
GRAMMAR = "Resources/staged/assets/" + SYNTAX


def grammar_digest(resources):
    matches = [r["sha256"] for r in resources if r.get("kind") == "grammar"
               and r.get("path") == SYNTAX and r.get("redistribute") is True]
    require(len(matches) == 1, "expected one approved grammar executable")
    return matches[0]


def _launch_inputs(app):
    # Match setup/bootstrap/unix/installed.rs::locate and unix.rs::bundle.
    # The final owner's identity and ancestors above the .app are only
    # meaningful after Finder copies the bundle to its destination.
    contents = app / "Contents"
    programs = contents / "MacOS"
    resources = contents / "Resources"
    staged = resources / "staged"
    for directory in (app, contents, programs, resources, staged):
        snapshot(directory, folder=True)
        require(not directory.lstat().st_mode & 0o022,
                "writable installed program or resource directory: " + directory.name)
    for name in ("triai-bootstrap", "triai-daemon", "triai-reader"):
        require(0 < snapshot(programs / name)[2] <= 1 << 30,
                "program exceeds desktop verification limit: " + name)
    require(0 < snapshot(staged / "resources.json")[2] <= 16 << 20,
            "resource manifest exceeds desktop verification limit")
    pending = [staged]
    remaining = 4096
    while pending:
        for path in pending.pop().iterdir():
            remaining -= 1
            require(remaining >= 0, "too many installed resource entries for desktop startup")
            mode = path.lstat().st_mode
            require(not mode & 0o022 and (stat.S_ISDIR(mode) or stat.S_ISREG(mode)),
                    "unsafe installed resource: " + path.name)
            if stat.S_ISDIR(mode):
                pending.append(path)


def installed(volume, target, host_sha256, sidecar_sha256, grammar_sha256, *, resources=None):
    apps = [p for p in volume.iterdir() if p.suffix.casefold() == ".app"]
    require(len(apps) == 1, "expected one top-level application")
    model = {}
    if resources and any(row["kind"] == "model" for row in resources):
        from resources.bundled_model import native_assets
        contents = apps[0] / "Contents"
        for path in (apps[0], contents, contents / "Resources", contents / "Resources/staged",
                     contents / "Resources/staged/assets"):
            snapshot(path, folder=True)
        model = native_assets(contents / "Resources/staged/assets", resources)
        require(model["launcher"] == contents / "Resources/staged/assets/model/triai-embed-worker",
                "wrong embedding worker")
    report = inspect_app(apps[0], target, host_sha256, model=model)
    host = report["executable"]
    require(host not in SIDECARS, "host collides with bundled program")
    expected = {"MacOS/" + k: v for k, v in {**sidecar_sha256, host: host_sha256}.items()}
    require(isinstance(grammar_sha256, str) and re.fullmatch("[0-9a-f]{64}", grammar_sha256)
            and grammar_sha256 not in expected.values(), "unapproved grammar executable")
    expected[GRAMMAR] = grammar_sha256
    if model:
        expected[model["launcher"].relative_to(contents).as_posix()] = digest(model["launcher"])
    actual = {name: item["sha256"] for name, item in report["images"].items()
              if item["kind"] == "executable"}
    require(actual == expected, "wrong, missing or extra installed program")
    _launch_inputs(apps[0])
    for rel in actual:
        mode = (apps[0] / "Contents" / rel).lstat().st_mode
        require(stat.S_ISREG(mode) and mode & 0o100 and not mode & 0o6022,
                "unsafe installed executable permissions")
    return report


def installed_icon(contents):
    """Follow only the bundle's local icon name. Never resolve a plist-supplied path."""
    plist = contents / "Info.plist"
    require(snapshot(plist)[2] <= 1024 * 1024, "oversize Info.plist")
    details = plistlib.loads(plist.read_bytes(), dict_type=UniquePlist)
    name = details.get("CFBundleIconFile")
    require(isinstance(name, str) and re.fullmatch(r"[A-Za-z0-9_-]+(?:\.icns)?", name)
            and not details.get("CFBundleIconName"), "invalid or overridden application icon")
    folder = contents / "Resources"
    snapshot(folder, folder=True)
    path = folder / (name if name.endswith(".icns") else name + ".icns")
    require(path in folder.iterdir(), "missing or misnamed application icon")
    size = snapshot(path)[2]
    info = path.lstat()
    require(16 <= size <= 64 * 1024 * 1024 and info.st_nlink == 1
            and not info.st_mode & 0o6133, "invalid installed icon file")
    with path.open("rb") as stream:
        require(stream.read(8) == b"icns" + size.to_bytes(4, "big"), "invalid icon container")
    return dict(path=path.relative_to(contents).as_posix(), sha256=digest(path))


def inspect_dmg(image, target, host_sha256, sidecar_sha256, resources):
    """Supply independent program hashes and approved resource entries on the main thread."""
    require(sys.platform == "darwin" and target in TARGETS, "macOS and a supported target required")
    require(isinstance(resources, list) and resources, "missing approved resource inventory")
    require(isinstance(sidecar_sha256, dict) and set(sidecar_sha256) == SIDECARS,
            "expected all five bundled program hashes")
    hashes = [host_sha256, *sidecar_sha256.values()]
    require(all(isinstance(h, str) and re.fullmatch("[0-9a-f]{64}", h) for h in hashes)
            and len(set(hashes)) == len(hashes), "invalid or reused program hash")
    image = Path(image)
    before = snapshot(image)
    require(image.suffix == ".dmg" and image.stat().st_nlink == 1, "expected one local DMG")
    image = image.resolve(strict=True)
    format_header(image)
    checksum = digest(image)
    grammar = grammar_digest(resources)
    with mounted(image, checksum) as volume:
        app = installed(volume, target, host_sha256, sidecar_sha256, grammar, resources=resources)
        placement = verify_placement(volume)
        contents = volume / app["bundle"] / "Contents"
        icon = installed_icon(contents)
        inventory = installed_resources(contents, resources)
        index = integration_index(contents / "Resources/staged/assets", resources)
        require(index.get("target") == target and index.get("version") == app["version"],
                "installed component inventory is for a different target or version")
    require(snapshot(image) == before and digest(image) == checksum,
            "DMG changed during inspection")
    return dict(scope="macos-mounted-programs-and-resources", target=target, image=image.name,
                size=before[2], sha256=checksum, application=app, resources=inventory,
                icon=icon, placement=placement, detached=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("image", type=Path)
    parser.add_argument("target", choices=TARGETS)
    parser.add_argument("host_sha256")
    parser.add_argument("sidecar_sha256", type=Path, help="JSON object of installed name to SHA-256")
    parser.add_argument("resources", type=Path, help="independently approved resources.json")
    args = parser.parse_args()
    result = inspect_dmg(args.image, args.target, args.host_sha256, load(args.sidecar_sha256),
                         load(args.resources))
    print(json.dumps(result, sort_keys=True, ensure_ascii=False, indent=2))
