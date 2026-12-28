"""Read-only Windows x64 inspection of an independently approved NSIS installation."""
import argparse
from contextlib import ExitStack
import ctypes
from ctypes import wintypes as w
import hashlib
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import unicodedata

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from resources import integration_index, require, verify_agent_assets, verify_resources
from stage_bundle import _stage_snapshot, binary
from verify_artifacts import check_commit, digest, snapshot, unique_object
from windows.offline import RUNTIMES, SIDECARS, TARGET, _literal
from windows.imports import installed_dependencies

PROGRAMS = {"triai-desktop.exe", *(name + ".exe" for name in SIDECARS)}
SYNTAX = "staged/assets/grammar/triai-syntax.exe"
NATIVE = PROGRAMS | {SYNTAX}
MANIFESTS = {"staged/resources.json", "staged/offline/resources.json"}
MAX_DOCUMENT = 4 * 1024 * 1024


def checksum(value):
    return isinstance(value, str) and re.fullmatch("[0-9a-f]{64}", value) and value.strip("0")


def document(path, expected):
    before = snapshot(path)
    require(0 < before[2] <= MAX_DOCUMENT and path.stat().st_nlink == 1, "invalid manifest file")
    data = path.read_bytes()
    require(hashlib.sha256(data).hexdigest() == expected and snapshot(path) == before,
            "manifest digest or identity mismatch")
    return json.loads(data.decode("utf-8"), object_pairs_hook=unique_object)


def inventory(path, expected):
    require(checksum(expected), "independent inventory SHA-256 required")
    record = document(path, expected)
    require(isinstance(record, dict) and set(record) == {
        "schema", "target", "commit", "version", "installer_sha256", "files"
    } and record["schema"] == "triai-windows-installed/1" and record["target"] == TARGET
        and re.fullmatch(r"[0-9]+\.[0-9]+\.[0-9]+", record["version"])
        and checksum(record["installer_sha256"]), "invalid installation identity")
    check_commit(record["commit"])
    files = record["files"]
    require(isinstance(files, dict) and len(files) <= 8192 and NATIVE | MANIFESTS <= files.keys(),
            "incomplete installed program or resource set")
    spellings = {}
    for name, pin in files.items():
        _literal(name)
        require(checksum(pin) and len(name) < 32768 and name.count("/") < 64,
                "invalid installed file entry")
        # Detect collisions in directory components as well as leaf names.
        parts = name.split("/")
        for i in range(1, len(parts) + 1):
            prefix = "/".join(parts[:i])
            key = unicodedata.normalize("NFC", prefix).casefold()
            require(spellings.setdefault(key, prefix) == prefix, "ambiguous installation path")
    require(len({files[name] for name in NATIVE}) == len(NATIVE), "reused executable")
    return record


def check_assets(root, files, version):
    app = document(root / "staged/resources.json", files["staged/resources.json"])
    runtime = document(root / "staged/offline/resources.json", files["staged/offline/resources.json"])
    require(isinstance(app, list) and app and isinstance(runtime, list) and len(runtime) == 2
            and {row["path"] for row in runtime} == RUNTIMES, "invalid installed resources")
    expected = PROGRAMS | MANIFESTS
    for rows, prefix in [(app, "staged/assets/"), (runtime, "staged/offline/assets/")]:
        for row in rows:
            _literal(row["license"])
            name = prefix + row["license"]
            require(name in files and files[name] == row["license_sha256"], "unapproved license")
            expected.add(name)
            if rows is app:
                _literal(row["path"])
                name = prefix + row["path"]
                require(name in files and files[name] == row["sha256"], "unapproved application asset")
                expected.add(name)
            else:
                require(row["kind"] == "runtime" and row["redistribute"] is True
                        and checksum(row["sha256"]) and name.lower().endswith(".txt")
                        and (root / name).read_text(encoding="utf-8").strip(), "invalid runtime notice")
    # NSIS may create its uninstaller. It must also be individually approved.
    require(all(name in expected or name.casefold() == "uninstall.exe" for name in files),
            "unrecognized installed file")
    assets = root / "staged/assets"
    verify_resources(assets, app)
    verify_agent_assets(assets, app)
    index = integration_index(assets, app)
    require(index["target"] == TARGET and index["version"] == version,
            "component inventory target or version mismatch")
    require(any(row["kind"] == "grammar" and "staged/assets/" + row["path"] == SYNTAX
                and row["sha256"] == files[SYNTAX] for row in app),
            "unapproved installed grammar executable")


class Windows:
    def __init__(self):
        require(os.name == "nt", "native Windows x64 required")
        kernel = ctypes.WinDLL("kernel32", use_last_error=True)

        def api(name, result, *params):
            fn = getattr(kernel, name)
            fn.argtypes, fn.restype = params, result
            return fn

        machine = api("IsWow64Process2", w.BOOL, w.HANDLE, ctypes.POINTER(w.WORD), ctypes.POINTER(w.WORD))
        current = api("GetCurrentProcess", w.HANDLE)
        emulated, native = w.WORD(), w.WORD()
        require(machine(current(), ctypes.byref(emulated), ctypes.byref(native))
                and emulated.value == 0 and native.value == 0x8664, "native x64 Python and Windows required")
        self.drive = api("GetDriveTypeW", w.UINT, w.LPCWSTR)
        self.open = api("CreateFileW", w.HANDLE, w.LPCWSTR, w.DWORD, w.DWORD, w.LPVOID,
                        w.DWORD, w.DWORD, w.HANDLE)
        self.close = api("CloseHandle", w.BOOL, w.HANDLE)

        def directory(name):
            buf = ctypes.create_unicode_buffer(32768)
            count = api(name, w.UINT, w.LPWSTR, w.UINT)(buf, len(buf))
            require(0 < count < len(buf), "missing system directory")
            return buf.value

        self.environment = {"SystemRoot": directory("GetSystemWindowsDirectoryW"),
                            "PATH": directory("GetSystemDirectoryW")}

    def validate(self, path):
        require(path.is_absolute() and re.fullmatch("[A-Za-z]:", path.drive)
                and self.drive(path.anchor) == 3 and len(path.parts) > 1, "local fixed drive required")
        _literal("/".join(path.parts[1:]))
        for parent in reversed(path.parents):
            snapshot(parent, folder=True)
        require(str(path.resolve(strict=True)) == str(path), "noncanonical installation input")

    def hold(self, stack, path, folder):
        # OPEN_EXISTING, OPEN_REPARSE_POINT. Retain directory handles without
        # delete sharing and file handles without write or delete sharing.
        before = snapshot(path, folder=folder)
        handle = self.open(str(path), 0x81 if folder else 0x80000000, 3 if folder else 1,
                           None, 3, 0x00200000 | (0x02000000 if folder else 0), None)
        if handle == w.HANDLE(-1).value:
            raise ctypes.WinError(ctypes.get_last_error())
        stack.callback(self.close, handle)
        require(before == snapshot(path, folder=folder), "installation changed while opening")


def verify(root, installer, manifest, expected):
    win = Windows()
    for path in (root, installer, manifest):
        win.validate(path)
    require(not manifest.is_relative_to(root) and not installer.is_relative_to(root)
            and installer.suffix.lower() == ".exe" and installer != manifest,
            "external installer and approval inventory required")
    with ExitStack() as locks:
        for directory in (*reversed(root.parents), root):
            if directory != Path(root.anchor):
                win.hold(locks, directory, True)
        win.hold(locks, manifest, False)
        win.hold(locks, installer, False)
        record = inventory(manifest, expected)
        files = record["files"]
        names = set(files)
        before = _stage_snapshot(root, names)
        for name in sorted(before.keys() - names - {""}, key=lambda item: item.count("/")):
            win.hold(locks, root / name, True)
        for name in names:
            win.hold(locks, root / name, False)

        def unchanged():
            require(_stage_snapshot(root, names) == before and digest(manifest) == expected
                    and installer.stat().st_nlink == 1 and digest(installer) == record["installer_sha256"]
                    and all(digest(root / name) == pin for name, pin in files.items())
                    and _stage_snapshot(root, names) == before, "changed or unapproved installed files")

        unchanged()
        check_assets(root, files, record["version"])
        for name in sorted(NATIVE):
            binary(root / name, TARGET)
            installed_dependencies(root / name, Path(win.environment["PATH"]))
        daemon = root / "triai-daemon.exe"
        # The third probe must use the pinned external inventory, never a
        # digest calculated from the executable under inspection.
        approved_daemon = files["triai-daemon.exe"]
        require(checksum(approved_daemon), "missing approved daemon digest")
        for args in (("--verify-reader-pair",), ("--verify-reader-startup",),
                     ("--verify-dedicated-reader-startup", approved_daemon)):
            unchanged()
            subprocess.run([str(daemon), *args], executable=str(daemon), cwd=root,
                           stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, close_fds=True,
                           timeout=30, check=True, env=win.environment)
        unchanged()
    return dict(schema="triai-windows-installed-check/1", target=TARGET,
                version=record["version"], commit=record["commit"], inventory_sha256=expected,
                installer_sha256=record["installer_sha256"], file_count=len(names),
                daemon_sha256=files["triai-daemon.exe"], reader_sha256=files["triai-reader.exe"],
                pair_verified=True, reader_started=True, empty_input_refused=True,
                dedicated_reader_started=True,
                isolation_checked=False, native_service=False, release_authorized=False)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__, allow_abbrev=False)
    parser.add_argument("root", type=Path)
    parser.add_argument("installer", type=Path)
    parser.add_argument("manifest", type=Path)
    parser.add_argument("inventory_sha256")
    args = parser.parse_args()
    try:
        result = verify(args.root, args.installer, args.manifest, args.inventory_sha256)
    except (OSError, AttributeError, KeyError, TypeError, ValueError, RecursionError,
            subprocess.SubprocessError) as error:
        parser.exit(1, f"Windows installation check failed: {error}\n")
    print(json.dumps(result, sort_keys=True))
