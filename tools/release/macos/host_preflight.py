"""Inspect read-only triAI .app inputs without running or mounting candidates."""
import argparse
import json
import os
from pathlib import Path
import plistlib
import stat
import struct
import sys

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent))
from build_identity import load
from resources import require
from verify_artifacts import digest, snapshot

TARGETS = {"aarch64-apple-darwin": (0x0100000C, 0),
           "x86_64-apple-darwin": (0x01000007, 3)}
MAGIC = bytes.fromhex("cffaedfe")
OTHER = {bytes.fromhex(v) for v in ("feedface", "cefaedfe", "feedfacf", "cafebabe",
                                    "bebafeca", "cafebabf", "bfbafeca")}
# LC_LOAD_DYLIB, LC_LOAD_WEAK_DYLIB, LC_REEXPORT_DYLIB, LC_LAZY_LOAD_DYLIB,
# LC_LOAD_UPWARD_DYLIB. The required-by-dyld high bit is part of the opcode.
LOADS = {0xC, 0x80000018, 0x8000001F, 0x20, 0x80000023}
RPATH, ID, DYLINKER = 0x8000001C, 0xD, 0xE
SYSTEM = ("/usr/lib/", "/System/Library/")


class UniquePlist(dict):
    def __setitem__(self, key, value):
        require(key not in self, "duplicate plist key")
        super().__setitem__(key, value)


def string(command, minimum):
    require(len(command) >= minimum, "short path command")
    offset = struct.unpack_from("<I", command, 8)[0]
    require(minimum <= offset < len(command), "invalid string offset")
    value, end, padding = command[offset:].partition(b"\0")
    require(value and end and not any(padding), "invalid path terminator")
    text = value.decode("utf-8")
    require(text.isprintable() and "\\" not in text, "unsafe load path")
    return text


def inspect_image(path, target, ceiling):
    """Read the thin 64-bit Mach header and walk the actual load commands."""
    with path.open("rb") as stream:
        header = stream.read(32)
        require(len(header) == 32 and header[:4] == MAGIC, "thin Mach-O required")
        cpu, subtype, kind, count, size = struct.unpack_from("<5I", header, 4)
        require((cpu, subtype & 0xFFFFFF) == TARGETS[target], "wrong CPU or specialized subtype")
        require(kind in (2, 6, 8) and 0 < count <= size // 8 and size <= 16 << 20,
                "invalid Mach-O type or command count")
        commands = stream.read(size)
        require(len(commands) == size, "truncated load commands")
        length = os.fstat(stream.fileno()).st_size
    minimum, rpaths, loads, names, loaders, entries, text = [], [], [], [], [], [], []
    pos = 0
    for _ in range(count):
        require(pos + 8 <= size, "short load command")
        tag, width = struct.unpack_from("<II", commands, pos)
        require(width >= 8 and width % 8 == 0 and pos + width <= size, "invalid load command")
        cmd = commands[pos:pos + width]
        pos += width
        if tag == 0x32:  # LC_BUILD_VERSION
            require(width >= 24, "short build version")
            platform, version, _, tools = struct.unpack_from("<4I", cmd, 8)
            require(platform == 1 and width == 24 + tools * 8, "non-macOS build or invalid tools")
            minimum.append(version)
        elif tag == 0x24:  # LC_VERSION_MIN_MACOSX
            require(width == 16 and target == "x86_64-apple-darwin", "legacy deployment target")
            minimum.append(struct.unpack_from("<I", cmd, 8)[0])
        elif tag in LOADS:
            loads.append(string(cmd, 24))
        elif tag == ID:
            names.append(string(cmd, 24))
        elif tag == RPATH:
            rpaths.append(string(cmd, 12))
        elif tag == DYLINKER:
            loaders.append(string(cmd, 12))
        elif tag == 0x19:  # LC_SEGMENT_64
            require(width >= 72 and width == 72 + 80 * struct.unpack_from("<I", cmd, 64)[0],
                    "invalid segment")
            start, length_in_file = struct.unpack_from("<QQ", cmd, 40)
            require(start + length_in_file <= length, "truncated segment")
            if cmd[8:24].rstrip(b"\0") == b"__TEXT":
                require(start == 0 and length_in_file > size + 32, "empty text segment")
                text.append(length_in_file)
        elif tag == 0x80000028:  # LC_MAIN
            require(width == 24, "invalid main command")
            entries.append(struct.unpack_from("<Q", cmd, 8)[0])
        else:
            require(tag not in {0x6, 0x7, 0x9, 0xF, 0x25, 0x27, 0x2F, 0x30, 0x80000035},
                    "unsupported platform or loader override")
    require(pos == size and len(text) == 1 and len(minimum) == 1, "incomplete Mach-O metadata")
    floor = 11 << 16 if target.startswith("aarch64") else 10 << 16
    require(floor <= minimum[0] <= ceiling, "incompatible deployment target")
    require(len(names) == int(kind == 6), "missing or misplaced library identity")
    if kind == 2:
        require(loaders == ["/usr/lib/dyld"] and len(entries) == 1 and
                32 + size <= entries[0] < text[0] and path.stat().st_mode & 0o111,
                "invalid executable or loader")
    else:
        require(not loaders and not entries, "executable command in library")
    version = minimum[0]
    return dict(kind={2: "executable", 6: "dylib", 8: "bundle"}[kind],
                minimum=f"{version >> 16}.{version >> 8 & 255}.{version & 255}",
                sha256=digest(path), install_name=names[0] if names else None,
                rpaths=rpaths, loads=loads)


def clean_suffix(value):
    return all(part not in ("", ".", "..") for part in value.split("/"))


def resolve_images(contents, images, *, model=None):
    """Resolve direct and inherited rpaths without consulting the host filesystem."""
    def local(name, loader, executable, *, directory=False):
        anchor, slash, suffix = name.partition("/")
        require(anchor in ("@loader_path", "@executable_path"), "external load path")
        current = (loader if anchor == "@loader_path" else executable).parent
        if directory and not slash:
            return current
        for part in suffix.split("/"):
            require(part not in ("", "."), "noncanonical path")
            if part == "..":
                require(current != contents, "load path escapes Contents")
                current = current.parent
            else:
                current /= part
        return current

    reached = set()
    for executable, record in images.items():
        if record["kind"] != "executable":
            continue
        work = [(executable, ())]
        if model and executable == model["launcher"]:
            # The offline encoder loads its exact ORT runtime by absolute
            # path after verifying its manifest, not via a Mach load command.
            work.append((model["runtime"], ()))
        seen = set()
        while work:
            loader, inherited = work.pop()
            if (loader, inherited) in seen:
                continue
            seen.add((loader, inherited))
            reached.add(loader)
            item = images[loader]
            own = [local(path, loader, executable, directory=True) for path in item["rpaths"]]
            # Multiple distinct hits are rejected, never selected by order.
            paths = frozenset((*own, *inherited))
            resolutions = {}
            for name in item["loads"]:
                if name.startswith(SYSTEM):
                    require(clean_suffix(name[1:]), "noncanonical system library")
                    continue
                if name.startswith("@rpath/"):
                    suffix = name[len("@rpath/"):]
                    require(clean_suffix(suffix), "unsafe rpath dependency")
                    choices = {folder / suffix for folder in paths if folder / suffix in images}
                    require(len(choices) == 1, "missing or ambiguous bundled library")
                    target = choices.pop()
                else:
                    target = local(name, loader, executable)
                require(target in images and images[target]["kind"] == "dylib",
                        "dependency is not a bundled dylib")
                resolutions[name] = target.relative_to(contents).as_posix()
                work.append((target, paths))
            require(item.setdefault("resolved", resolutions) == resolutions, "conflicting dependency paths")
    require(reached == set(images), "unresolved plugin or unreferenced Mach-O")


def inspect_app(app, target, expected_sha256, *, model=None):
    require(target in TARGETS, "unsupported target")
    config = load(HERE.parents[2] / "apps/desktop/src-tauri/tauri.conf.json")
    minimum = load(HERE / "bundle.json")["macOS"]["minimumSystemVersion"]
    require(minimum == "14.0", "unexpected macOS floor")
    # Keep the existing installation path independent of the display label.
    require(app.name == "triAI.app" and not app.is_symlink(),
            "wrong application directory")
    root = app.resolve(strict=True)
    top = snapshot(root, folder=True)
    contents = root / "Contents"
    require(list(root.iterdir()) == [contents], "unexpected application root entries")
    snapshot(contents, folder=True)
    plist = contents / "Info.plist"
    before = snapshot(plist)
    require(before[2] <= 1024 * 1024, "oversize Info.plist")
    details = plistlib.loads(plist.read_bytes(), dict_type=UniquePlist)
    plist_hash = digest(plist)
    require(details["CFBundleIdentifier"] == config["identifier"] and
            details["CFBundleDisplayName"] == config["productName"] and
            details["CFBundleShortVersionString"] == config["version"] and
            details["CFBundlePackageType"] == "APPL" and
            details["LSMinimumSystemVersion"] == minimum and
            not {"LSMinimumSystemVersionByArchitecture", "LSEnvironment"} & details.keys(),
            "bundle identity, deployment target or environment override")
    name = details["CFBundleExecutable"]
    # The Cargo package has a single src/main.rs and no binary name override.
    require(name == config.get("mainBinaryName", "triai-desktop") == "triai-desktop",
            "unexpected desktop binary name")
    main = contents / "MacOS" / name
    images = {}
    pending = [contents]
    stamps = {}
    while pending:
        folder = pending.pop()
        stamps[folder] = snapshot(folder, folder=True)
        for path in sorted(folder.iterdir()):
            mode = path.lstat().st_mode
            if stat.S_ISDIR(mode):
                pending.append(path)
                continue
            stamps[path] = snapshot(path)
            require(path.stat().st_nlink == 1, "shared bundle input")
            with path.open("rb") as stream:
                magic = stream.read(4)
            require(magic not in OTHER, "fat, swapped or 32-bit image")
            if magic != MAGIC:
                require(not mode & 0o111 and path.suffix.lower() not in (".dylib", ".so", ".node")
                        and path.parent != contents / "MacOS", "non-native executable or library")
                continue
            require(not mode & 0o6022, "unsafe Mach-O permissions: " + path.name)
            item = inspect_image(path, target, 14 << 16)
            install_name = item["install_name"]
            if install_name:
                prefix, _, suffix = install_name.partition("/")
                require(prefix in ("@rpath", "@loader_path", "@executable_path") and
                        clean_suffix(suffix), "non-relocatable dylib identity")
            images[path] = item
    require(main in images and images[main]["kind"] == "executable" and
            images[main]["sha256"] == expected_sha256, "wrong production host")
    if model:
        require(images.get(model["launcher"], {}).get("kind") == "executable"
                and images.get(model["runtime"], {}).get("kind") == "dylib",
                "wrong model launcher or runtime image")
    resolve_images(contents, images, model=model)
    require(snapshot(root, folder=True) == top and snapshot(plist) == before and
            all(snapshot(path, folder=path.is_dir()) == stamp
            for path, stamp in stamps.items()), "bundle changed during inspection")
    return dict(scope="macos-host-input-only", target=target, minimum=minimum, bundle=app.name,
                version=config["version"], executable=name, plist_sha256=plist_hash,
                images={k.relative_to(contents).as_posix(): v for k, v in images.items()})


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("target", choices=TARGETS)
    parser.add_argument("application", type=Path)
    parser.add_argument("host_sha256", help="independently approved production host digest")
    args = parser.parse_args()
    print(json.dumps(inspect_app(args.application, args.target, args.host_sha256),
                     sort_keys=True, ensure_ascii=False, indent=2))
