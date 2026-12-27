"""Inspect a native LadybugDB archive without loading or rewriting it."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import platform
import re
import stat
import subprocess
import tempfile


APPLE = {"aarch64-apple-darwin": "arm64", "x86_64-apple-darwin": "x86_64"}
WINDOWS = "x86_64-pc-windows-msvc"
LINUX = "x86_64-unknown-linux-gnu"
REQUIRED = {b"triai_lbug_ZSTD_compress", b"triai_lbug_ZSTD_decompress", b"triai_lbug_ZSTD_isError"}
NM = re.compile(rb"^\s*(?:[0-9a-fA-F]+\s+)?([A-Za-z?])\s+(\S+)\s*$")
COFF = re.compile(rb"\s*[0-9A-Fa-f]+\s+[0-9A-Fa-f]{8}\s+(SECT[0-9A-Fa-f]+|UNDEF)"
                  rb"\s+notype\s+(?:\(\)\s+)?(External|WeakExternal)\s*\|\s*"
                  rb"((?:__imp_)?(?:triai_lbug_)?ZSTD_[A-Za-z0-9_]+)\s*")


# dumpbin /symbols also prints local C helpers, unlike nm -g. A defined
# section-local symbol cannot satisfy an external reference or a required API.
COFF_LOCAL = re.compile(rb"\s*[0-9A-Fa-f]+\s+[0-9A-Fa-f]{8}\s+SECT[0-9A-Fa-f]+\s+"
                        rb"notype\s+(?:\(\)\s+)?Static\s*\|\s*(?:triai_lbug_)?ZSTD_[A-Za-z0-9_]+\s*")


def command(target):
    host = platform.system()
    if host == "Darwin" and target in APPLE:
        return ["/usr/bin/nm", "-arch", APPLE[target], "-g"]
    if host == "Linux" and target == LINUX:
        return ["/usr/bin/nm", "-g"]
    if host == "Windows" and target == WINDOWS:
        # Never search the directory of the candidate for an executable.
        roots = [Path(os.environ.get("VCToolsInstallDir", "")) / "bin/Hostx64/x64"]
        roots.extend(Path(p) for p in os.environ.get("PATH", "").split(os.pathsep))
        for root in roots:
            tool = root / "dumpbin.exe"
            if tool.is_absolute() and tool.is_file():
                return [str(tool), "/nologo", "/symbols"]
        raise ValueError("MSVC x64 dumpbin.exe required")
    raise ValueError("unsupported host or target")


def inventory(lines, target):
    definitions, references = set(), set()
    for line in lines:
        if target == WINDOWS and (b"LTCG" in line or re.search(rb"\bLNK[0-9]{4}\b", line)):
            raise ValueError("unreadable or unsupported COFF member")
        if b"ZSTD_" not in line:
            continue
        if target == WINDOWS:
            match = COFF.fullmatch(line)
            if not match:
                if COFF_LOCAL.fullmatch(line):
                    continue
                if re.search(rb"\|\s*_*(?:imp_+)*(?:triai_lbug_)?ZSTD_", line):
                    fields = line.partition(b"|")[0][:96]
                    raise ValueError(f"unrecognized COFF compression symbol fields: {fields!r}")
                continue
            section, storage, name = match.groups()
            # An import-address slot can itself have a section and external
            # linkage. It must never stand in for the referenced function.
            defined = (section != b"UNDEF" and storage == b"External"
                       and not name.startswith(b"__imp_"))
            if defined and name in REQUIRED and b"()" not in line.partition(b"|")[0]:
                raise ValueError("expected COFF compression functions")
        else:
            match = NM.match(line)
            if not match:
                raise ValueError("unrecognized nm compression symbol")
            kind, name = match.groups()
            defined = kind == b"T"
            if target in APPLE:
                name = name.removeprefix(b"_")
        # C++ mangled private helpers may contain the substring ZSTD_.
        # Check the actual C linkage names, including import and weak aliases.
        name = name.removeprefix(b"__imp_")
        if name.lstrip(b"_").startswith(b"ZSTD_"):
            raise ValueError("unisolated LadybugDB Zstd symbol")
        if name.startswith(b"triai_lbug_ZSTD_"):
            if target != WINDOWS and not defined and kind not in (b"U", b"w"):
                raise ValueError("unexpected renamed compression symbol type")
            (definitions if defined else references).add(name)
    if not REQUIRED <= definitions:
        raise ValueError("missing renamed LadybugDB compression definitions")
    return len(definitions), len(references)


def stamp(path):
    info = path.lstat()
    if not stat.S_ISREG(info.st_mode) or getattr(info, "st_file_attributes", 0) & 0x400:
        raise ValueError("regular static archive required")
    return info.st_dev, info.st_ino, info.st_size, info.st_mtime_ns, info.st_ctime_ns


def verify(path, target):
    path = Path(path).absolute()
    before = stamp(path)
    checksum = hashlib.sha256()
    with path.open("rb") as stream:
        if stream.read(8) != b"!<arch>\n":
            raise ValueError("expected a non-thin native static archive")
        stream.seek(0)
        for block in iter(lambda: stream.read(1024 * 1024), b""):
            checksum.update(block)
    # Symbol listings for a full release archive can exceed available RAM.
    with tempfile.TemporaryFile() as output, tempfile.TemporaryFile() as errors:
        subprocess.run([*command(target), str(path)], stdin=subprocess.DEVNULL,
                       stdout=output, stderr=errors, env=dict(os.environ, LC_ALL="C"),
                       check=True, timeout=300)
        errors.seek(0)
        if any(line.strip() and not line.rstrip().endswith(b"no symbols") for line in errors):
            raise ValueError("incomplete archive inspection")
        output.seek(0)
        definitions, references = inventory(output, target)
    if before != stamp(path):
        raise ValueError("archive changed during inspection")
    return dict(target=target, sha256=checksum.hexdigest(), renamed_definitions=definitions,
                renamed_references=references)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("archive", type=Path)
    parser.add_argument("target", choices=[*APPLE, LINUX, WINDOWS])
    args = parser.parse_args()
    try:
        report = verify(args.archive, args.target)
    except (ValueError, OSError, subprocess.SubprocessError) as error:
        parser.exit(1, f"LadybugDB archive inspection failed: {error}\n")
    print(json.dumps(report, sort_keys=True))


if __name__ == "__main__":
    main()
