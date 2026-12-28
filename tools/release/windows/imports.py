"""Offline x64 PE import audit. Never load a candidate or search its directory."""
import argparse
import ctypes
import json
import os
from pathlib import Path
import re
import struct
import subprocess
import sys

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from verify_artifacts import digest, snapshot

TARGET = "x86_64-pc-windows-msvc"
# A build machine may have unrelated third-party DLLs in System32. Require
# both a known system name and a real native system file for ordinary imports.
SYSTEM = frozenset(name + ".dll" for name in """
    advapi32 avrt bcrypt bcryptprimitives cabinet cfgmgr32 clbcatq combase comctl32
    comdlg32 coremessaging crypt32 cryptbase cryptnet cryptsp d2d1 d3d11 d3d12
    d3dcompiler_47 dbghelp dcomp dnsapi dwmapi dwrite dxgi dxva2 faultrep fwpuclnt
    gdi32 gdiplus hid imagehlp imm32 iphlpapi kernel32 kernelbase ksuser mpr
    msasn1 mscoree msctf msimg32 msvcrt mswsock ncrypt netapi32 normaliz ntdll
    ole32 oleacc oleaut32 opengl32 pdh powrprof profapi propsys psapi rasapi32
    rpcrt4 secur32 setupapi shell32 shcore shlwapi sspicli synchroniz ucrtbase
    uiautomationcore urlmon user32 userenv usp10 uxtheme version webio wevtapi
    windows.storage windowscodecs winhttp wininet winmm winnsi winspool wintrust
    winusb wlanapi wldap32 ws2_32 wtsapi32
""".split()) | {"winspool.drv"}
VC_REDIST = frozenset("""
    concrt140.dll msvcp140.dll msvcp140_1.dll msvcp140_2.dll msvcp140_atomic_wait.dll
    msvcp140_codecvt_ids.dll vcruntime140.dll vcruntime140_1.dll vcomp140.dll
""".split())
API_SET = re.compile(r"(?:api|ext)-ms-win-(?:[a-z0-9]+-)+l[0-9]+-[0-9]+-[0-9]+\.dll")


def require(ok, reason):
    if not ok:
        raise ValueError(reason)


def _tools():
    require(os.name == "nt" and ctypes.sizeof(ctypes.c_void_p) == 8,
            "native x64 Windows and LLVM required")
    kernel = ctypes.WinDLL("kernel32")
    emulated, machine = ctypes.c_ushort(), ctypes.c_ushort()
    require(kernel.IsWow64Process2(ctypes.c_void_p(-1), ctypes.byref(emulated),
                                  ctypes.byref(machine)) and not emulated.value
            and machine.value == 0x8664, "native x64 Windows required")
    buffer = ctypes.create_unicode_buffer(32768)
    n = kernel.GetSystemDirectoryW(buffer, len(buffer))
    require(0 < n < len(buffer), "missing native system directory")
    system = Path(buffer.value)
    n = kernel.GetSystemWindowsDirectoryW(buffer, len(buffer))
    require(0 < n < len(buffer), "missing Windows directory")
    windows = buffer.value
    # Resolve CSIDL_PROGRAM_FILES through Windows, not PATH or a candidate's
    # environment. Only the administrator-installed native LLVM is eligible.
    shell = ctypes.WinDLL(str(system / "shell32.dll"))
    require(shell.SHGetFolderPathW(None, 0x26, None, 0, buffer) == 0, "missing Program Files")
    tool = Path(buffer.value) / "LLVM/bin/llvm-readobj.exe"
    for parent in tool.parents:
        snapshot(parent, folder=True)
    snapshot(tool)
    return tool, system, {"SystemRoot": windows, "PATH": str(system), "LC_ALL": "C"}


def _name(raw):
    require(re.fullmatch(rb"[a-zA-Z0-9][a-zA-Z0-9._-]{0,249}\.(?:dll|drv)", raw, re.I),
            "unrecognized PE dependency name")
    return raw.decode("ascii").lower()


def _reader(stream):
    def read(offset, count):
        stream.seek(offset)
        data = stream.read(count)
        require(len(data) == count, "truncated image")
        return data
    return read


def _header(read, *, library):
    header = read(0, 64)
    pe = int.from_bytes(header[60:], "little")
    require(header[:2] == b"MZ" and pe >= 64, "invalid DOS header")
    coff = read(pe, 24)
    sections, length, flags = struct.unpack_from("<H12xHH", coff, 6)
    require(coff[:6] == b"PE\0\0\x64\x86" and 0 < sections <= 96 and flags & 2
            and bool(flags & 0x2000) == library, "wrong x64 PE image or DLL type")
    optional = read(pe + 24, length)
    require(length >= 112 and optional[:2] == b"\x0b\x02", "expected PE32+")
    return pe, sections, optional


def _directories(path, *, library=False):
    """Check both descriptor lists, even if a tool omits a malformed block."""
    with path.open("rb") as stream:
        read = _reader(stream)
        pe, sections, optional = _header(read, library=library)
        length = len(optional)
        count = int.from_bytes(optional[108:112], "little")
        require(2 <= count <= 16 and 112 + 8 * count <= length, "invalid PE data directories")
        table = [struct.unpack_from("<IIII", read(pe + 24 + length + 40 * i, 40), 8)
                 for i in range(sections)]

        def locate(rva):
            locations = [(start + rva - base, size - (rva - base))
                         for _, base, size, start in table if base <= rva < base + size]
            require(len(locations) == 1, "unmapped or ambiguous import RVA")
            return locations[0]

        def names(index, width, name_index):
            if index >= count:
                return []
            rva, size = struct.unpack_from("<II", optional, 112 + 8 * index)
            if not rva and not size:
                return []
            offset, remaining = locate(rva)
            require(rva and width <= size <= remaining, "invalid PE import directory")
            imports = []
            for i in range(min(size // width, 4097)):
                entry = read(offset + i * width, width)
                if not any(entry):
                    return sorted(imports)
                if index == 13:
                    require(entry[:4] == b"\x01\0\0\0", "unsupported delay import descriptor")
                address = struct.unpack_from("<I", entry, name_index)[0]
                start, available = locate(address)
                raw = read(start, min(available, 256))
                require(b"\0" in raw, "unterminated library name")
                imports.append(_name(raw.split(b"\0", 1)[0]))
            raise ValueError("unterminated or excessive PE import table")

        return names(1, 20, 12), names(13, 32, 4)


def installed_dependencies(path, system):
    """No LLVM or candidate execution on the clean installation machine."""
    regular, delayed = _directories(path)
    require(regular, "missing installed PE imports")
    for name in sorted(set(regular + delayed)):
        # API-set contracts are resolved by the loader, not physical files.
        if API_SET.fullmatch(name):
            continue
        require(name in SYSTEM or name in VC_REDIST, "unapproved installed dependency: " + name)
        # At installation time the redistributable must also be present.
        # Never resolve through PATH, the current directory or a DLL search.
        dependency = system / name
        before = snapshot(dependency)
        with dependency.open("rb") as stream:
            _header(_reader(stream), library=True)
        require(snapshot(dependency) == before, "installed dependency changed: " + name)


def _report(data):
    lines = [line.strip() for line in data.splitlines() if line.strip()]
    require(len(lines) >= 5 and lines[0].startswith(b"File: ") and lines[1:4] == [
        b"Format: COFF-x86-64", b"Arch: x86_64", b"AddressSize: 64bit"],
        "missing or unexpected x64 LLVM report")
    groups = {b"Import {": [], b"DelayImport {": []}
    block = name = None
    nested = False
    for line in lines[4:]:
        if block is None:
            require(line in groups, "unrecognized LLVM import block")
            block = line
        elif line == b"}":
            if nested:
                nested = False
                continue
            require(name is not None, "missing import name")
            groups[block].append(name)
            block = name = None
        elif line == b"Import {":
            require(not nested and block == b"DelayImport {", "unexpected nested import")
            nested = True
        elif line.startswith(b"Name:"):
            require(name is None and not nested, "duplicate import name")
            name = _name(line[5:].strip())
        else:
            require(b":" in line and not line.endswith(b"{"), "malformed LLVM report")
    require(block is None and any(groups.values()), "empty or unfinished LLVM report")
    return sorted(groups[b"Import {"]), sorted(groups[b"DelayImport {"])


def verify(path, *, library=False):
    path = Path(path).absolute()
    try:
        before = snapshot(path)
        checksum = digest(path)
        regular, delayed = _directories(path, library=library)
        tool, system, env = _tools()
        result = subprocess.run([str(tool), "--coff-imports", str(path)], cwd=tool.parent,
                                stdin=subprocess.DEVNULL, capture_output=True, timeout=60,
                                env=env, check=True)
        require(not result.stderr.strip(), "LLVM reported an import diagnostic")
        require(_report(result.stdout) == (regular, delayed), "incomplete PE dependency report")
        for name in sorted(set(regular + delayed)):
            if name in VC_REDIST or API_SET.fullmatch(name):
                continue
            require(name in SYSTEM and (system / name).is_file(),
                    "unapproved Windows dependency: " + name)
            snapshot(system / name)
        require(digest(path) == checksum and snapshot(path) == before, "image changed during audit")
        return dict(target=TARGET, sha256=checksum, imports=sorted(set(regular)),
                    delay_imports=sorted(set(delayed)))
    except (OSError, AttributeError, subprocess.SubprocessError, struct.error) as error:
        raise ValueError("Windows LLVM import inspection unavailable or failed") from error


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__, allow_abbrev=False)
    parser.add_argument("image", type=Path)
    args = parser.parse_args()
    try:
        print(json.dumps(verify(args.image), sort_keys=True))
    except ValueError as error:
        parser.exit(1, f"Windows import inspection failed: {error}\n")
