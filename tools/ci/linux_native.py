"""Ubuntu 24.04 x86_64 source-build ABI gate. Only inspect trusted build outputs."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import tempfile

RUNTIME = Path("/usr/lib/x86_64-linux-gnu/libstdc++.so.6")
LOADER = "/lib64/ld-linux-x86-64.so.2"
TOOLS = {
    "CC": "/usr/bin/gcc-13",
    "CXX": "/usr/bin/g++-13",
    "CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_LINKER": "/usr/bin/gcc-13",
}
BLOCKED = {
    "LD_LIBRARY_PATH", "LD_PRELOAD", "LD_AUDIT", "LIBRARY_PATH", "COMPILER_PATH",
    "GCC_EXEC_PREFIX", "CPATH", "CPLUS_INCLUDE_PATH", "C_INCLUDE_PATH",
    "CMAKE_PREFIX_PATH", "CMAKE_TOOLCHAIN_FILE", "RUSTFLAGS", "CARGO_ENCODED_RUSTFLAGS",
    "CFLAGS", "CXXFLAGS", "LDFLAGS", "CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS",
    "CARGO_TARGET_DIR", "TARGET_CC", "TARGET_CXX",
}


def require(condition, message):
    if not condition:
        raise ValueError(message)


def environment(env):
    for k, v in env.items():
        if v and (k in BLOCKED or k.startswith(("CC_x86_64", "CXX_x86_64", "CXXFLAGS_x86_64"))):
            raise ValueError(f"unexpected toolchain override: {k}")
    for name, tool in TOOLS.items():
        require(env.get(name, tool) == tool, f"unexpected {name}")
    require(env.get("LBUG_BUILD_FROM_SOURCE") == "1", "source build required")


def output(*args):
    return subprocess.check_output(args, text=True, env={"LC_ALL": "C", "PATH": "/usr/bin:/bin"})


def versions(text, section):
    mode = None
    names = set()
    for line in text.splitlines():
        if line.startswith("Version "):
            mode = line.split()[1]
        if mode == section:
            names.update(re.findall(r"\bName: ((?:CXXABI|GLIBCXX)_[\w.]+)", line))
    require(any(n.startswith("GLIBCXX_") for n in names), f"no GLIBCXX {section} entries")
    return names


def audit(dynamic, needs, definitions):
    require("(RPATH)" not in dynamic and "(RUNPATH)" not in dynamic,
            "embedded library search path")
    libs = re.findall(r"\(NEEDED\).*?\[([^]]+)\]", dynamic)
    require("libstdc++.so.6" in libs and not any(
        "/" in lib or lib.startswith(("libc++", "liblbug", "libladybug")) for lib in libs
    ), "expected static lbug and a system C++ runtime")
    required = versions(needs, "needs")
    missing = required - versions(definitions, "definition")
    require(not missing, "system libstdc++ lacks " + ", ".join(sorted(missing)))
    return sorted(required)


def mapped(text):
    paths = []
    for name, path in re.findall(r"^\s*(\S+) => (\S+)", text, re.M):
        require(path.startswith(("/lib/", "/lib64/", "/usr/lib/", "/usr/lib64/")),
                f"unresolved or external library: {name}")
        require(Path(path).resolve().as_posix().startswith(("/usr/lib/", "/usr/lib64/", "/lib/", "/lib64/")),
                f"redirected library: {name}")
        require(not name.startswith(("libc++", "liblbug", "libladybug")), "mixed native libraries")
        if name.startswith("libstdc++."):
            paths.append(Path(path).resolve())
    require(paths == [RUNTIME.resolve()], "unexpected libstdc++ mapping")


def digest(path):
    h = hashlib.sha256()
    with path.open("rb") as stream:
        for chunk in iter(lambda: stream.read(1024 * 1024), b""):
            h.update(chunk)
    return h.hexdigest()


def verify(binary):
    def elf(option, path):
        return output("/usr/bin/readelf", "-W", option, path)
    require(binary.is_file() and not binary.is_symlink(), "expected regular binary")
    require(f"Requesting program interpreter: {LOADER}]" in elf("-l", binary), "wrong interpreter")
    required = audit(elf("-d", binary), elf("-V", binary), elf("-V", RUNTIME))
    listing = output(LOADER, "--list", binary.resolve())
    mapped(listing)
    print(json.dumps(dict(binary=binary.name, sha256=digest(binary), required=required,
                          runtime=str(RUNTIME.resolve()), runtime_sha256=digest(RUNTIME),
                          loaded=listing.splitlines()), sort_keys=True))


def prepare():
    release = Path("/etc/os-release").read_text()
    require(re.search(r'^ID="?ubuntu"?$', release, re.M) and
            re.search(r'^VERSION_ID="?24\.04"?$', release, re.M), "Ubuntu 24.04 required")
    print(output("/usr/bin/dpkg-query", "-W", "gcc-13", "g++-13", "libstdc++6",
                 "libstdc++-13-dev", "libssl-dev", "libc6", "binutils"))
    # Hosted runners may install CMake outside the distribution package manager.
    cmake = shutil.which("cmake")
    require(cmake and Path(cmake).is_absolute(), "cmake executable required")
    print(cmake, output(cmake, "--version"))
    for key in ("CC", "CXX"):
        tool = TOOLS[key]
        require(output(tool, "-dumpmachine").strip() == "x86_64-linux-gnu" and
                output(tool, "-dumpversion").strip() == "13", "unexpected compiler")
    selected = output(TOOLS["CXX"], "-print-file-name=libstdc++.so.6").strip()
    require(Path(selected).resolve(strict=True) == RUNTIME.resolve(strict=True),
            "compiler selects non-system runtime")
    with tempfile.TemporaryDirectory() as directory:
        src, binary = Path(directory)/"format.cpp", Path(directory)/"format"
        src.write_text('#include <format>\nint main(){return std::format("{}",42)!="42";}\n')
        output(TOOLS["CXX"], "-std=c++20", src, "-o", binary)
        verify(binary)
        output(binary)


def executables(messages):
    expected = {"native", "native_libraries", "native_cancel", "commit_crash"}
    found = {}
    for line in messages:
        record = json.loads(line)
        if record["reason"] != "compiler-artifact" or not record.get("executable"):
            continue
        target = record["target"]
        if "test" not in target["kind"] or target["name"] not in expected:
            continue
        require(target["name"] not in found, "duplicate native executable")
        found[target["name"]] = Path(record["executable"])
    require(set(found) == expected, "incomplete Cargo native test set")
    return found.values()


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    action = parser.add_mutually_exclusive_group(required=True)
    action.add_argument("--prepare", action="store_true")
    action.add_argument("--cargo-json", type=Path)
    action.add_argument("--binary", type=Path)
    args = parser.parse_args()
    environment(os.environ)
    if args.prepare:
        prepare()
    elif args.cargo_json:
        with args.cargo_json.open(encoding="utf-8") as messages:
            for exe in executables(messages):
                verify(exe)
    else:
        verify(args.binary)
