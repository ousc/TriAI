"""Read-only ELF preflight for sibling triai-daemon and triai-reader on Linux x86_64.

Run python3 -B tools/release/linux/pair_preflight.py STAGE [--reader-cargo-json BUILD.jsonl].
No binary, interpreter or linker from STAGE is executed. The report is not release approval.
"""
import argparse
from dataclasses import dataclass
import hashlib
import json
import os
from pathlib import Path
import re
import subprocess
import sys

LOADER = "/lib64/ld-linux-x86-64.so.2"
ROOTS = tuple(map(Path, ("/usr/lib/x86_64-linux-gnu", "/lib/x86_64-linux-gnu",
                        "/usr/lib64", "/lib64")))
PURE = {"ld-linux-x86-64.so.2", "libc.so.6", "libgcc_s.so.1", "libpthread.so.0",
        "libdl.so.2", "libm.so.6", "librt.so.1", "libutil.so.1"}
CPP = "libstdc++.so.6"


def require(ok, message):
    if not ok:
        raise ValueError(message)


def sha(path):
    value = hashlib.sha256()
    with path.open("rb") as src:
        for chunk in iter(lambda: src.read(1024*1024),b""):
            value.update(chunk)
    return value.hexdigest()


@dataclass
class Elf:
    dependencies: tuple
    definitions: set
    needs: dict


def parse(text, program):
    require("ELF64" in text and "little endian" in text
            and "Advanced Micro Devices X86-64" in text, "wrong ELF target")
    require(re.search(r"Type:\s+(?:DYN|EXEC)\b",text), "not executable or shared")
    require(not re.search(r"\((RPATH|RUNPATH|AUDIT|DEPAUDIT|FILTER|AUXILIARY)\)",text),
            "unexpected embedded loader override")
    if program:
        require(re.findall(r"Requesting program interpreter: ([^\]]+)",text)==[LOADER],
                "wrong ELF interpreter")
    libs = tuple(re.findall(r"\(NEEDED\)[^\n]*?\[([^\]]+)\]",text))
    require(len(libs)==text.count("(NEEDED)") and len(libs)==len(set(libs)) and
            all(re.fullmatch(r"[A-Za-z0-9_+.-]+\.so(?:\.[0-9]+)*",lib) for lib in libs),
            "unexpected dynamic dependency")
    needs, defs = {}, set()
    mode = current = None
    for line in text.splitlines():
        if line.startswith("Version "):
            mode, current = line.split()[1], None
        file = re.search(r"\bFile:\s+(\S+)",line)
        if mode=="needs" and file:
            current = file[1]
            require(current in libs,"version requirement for undeclared dependency")
        version = re.search(r"\bName:\s+(\S+)",line)
        if version and mode=="needs":
            require(current is not None,"version requirement without provider")
            needs.setdefault(current,set()).add(version[1])
        elif version and mode=="definition":
            defs.add(version[1])
    if program:
        require("libc.so.6" in needs,"missing glibc ABI requirements")
    return Elf(libs,defs,needs)


def inspect(path, program):
    result = subprocess.run(["/usr/bin/readelf","-W","-h","-l","-d","-V",path.absolute()],
                            text=True,capture_output=True,timeout=30,
                            env={"LC_ALL":"C","PATH":"/usr/bin:/bin"})
    require(result.returncode==0 and not result.stderr.strip(), "readelf rejected "+path.name)
    return parse(result.stdout,program)


def system(lib):
    paths = {(root/lib).resolve(strict=True) for root in ROOTS if (root/lib).is_file()}
    require(len(paths)==1, "missing or ambiguous system library: "+lib)
    path = paths.pop()
    require(path.parent in ROOTS, "library redirects outside system roots: "+lib)
    return path


def audit(program, reader, resolve):
    pending = [("program",program)]
    providers, problems = {}, []
    while pending:
        owner, item = pending.pop()
        for name in item.dependencies:
            if name not in providers:
                if reader and name not in PURE:
                    problems.append("reader dependency outside pure runtime: "+name)
                if name.startswith(("libc++","liblbug","libladybug")) or (
                        name.startswith("libstdc++") and name!=CPP):
                    problems.append("unexpected native runtime: "+name)
                provider = resolve(name)
                providers[name] = provider
                pending.append((name,provider))
            missing = item.needs.get(name,set()) - providers[name].definitions
            if missing:
                problems.append(f"{owner} needs {name}: missing "+", ".join(sorted(missing)))
    if not reader:
        if CPP not in program.dependencies or not any(
                v.startswith("GLIBCXX_") for v in program.needs.get(CPP,set())):
            problems.append("native daemon lacks a direct versioned system libstdc++ dependency")
    require(not problems,"; ".join(problems))
    return sorted(providers)


def receipt(messages, reader_digest):
    found = False
    finished = False
    for line in messages:
        item = json.loads(line)
        require(not finished,"data after cargo completion")
        if item["reason"]=="build-finished":
            finished = item["success"] is True
            require(finished,"cargo build failed")
        if item["reason"]!="compiler-artifact":
            continue
        name = item["target"]["name"]
        require(name not in {"lbug","lbug_sys","ladybug"} and not (
            name in {"triai_store","triai_daemon","triai-reader"} and "native" in item["features"]),
            "native Cargo graph in reader build")
        if name=="triai-reader" and item.get("executable"):
            path = Path(item["executable"])
            require(not found and item["target"]["kind"]==["bin"] and path.name=="triai-reader"
                    and path.is_absolute() and path.is_file() and not path.is_symlink()
                    and sha(path)==reader_digest,"reader build output mismatch")
            found = True
    require(found and finished,"missing reader Cargo build evidence")


def preflight(stage, cargo, env):
    require(stage.is_dir() and not stage.is_symlink(), "missing or redirected stage")
    errors, report = [], {"static_only":True,"reader_build":"not_supplied","programs":{},"libraries":{}}
    for name in ("LD_LIBRARY_PATH","LD_PRELOAD","LD_AUDIT","LD_RUN_PATH","LIBRARY_PATH"):
        if env.get(name):
            errors.append("unexpected environment: "+name)
    try:
        require(Path(LOADER).resolve(strict=True)==system("ld-linux-x86-64.so.2"),
                "program interpreter differs from system loader")
    except (ValueError,OSError) as exc:
        errors.append(str(exc))
    cache = {}

    def resolve(name):
        if name not in cache:
            path = system(name)
            cache[name] = inspect(path,False)
            report["libraries"][name] = dict(path=str(path),sha256=sha(path))
        return cache[name]

    for name in ("triai-daemon","triai-reader"):
        reader = name=="triai-reader"
        path = stage/name
        row = report["programs"][name] = {"compatible":False}
        try:
            require(path.is_file() and not path.is_symlink() and os.access(path,os.X_OK),
                    "missing, redirected or nonexecutable")
            row["sha256"] = sha(path)
            elf = inspect(path,True)
            row["needed"] = {k:sorted(elf.needs.get(k,set())) for k in elf.dependencies}
            row["closure"] = audit(elf,reader,resolve)
            row["compatible"] = True
            if reader and cargo:
                report["reader_build"] = "rejected"
                with cargo.open(encoding="utf-8") as src:
                    receipt(src,row["sha256"])
                report["reader_build"] = "matched"
        except (KeyError,TypeError,ValueError,OSError,subprocess.SubprocessError) as exc:
            errors.append(f"{name}: {exc}")
    report["errors"] = errors
    return report


if __name__=="__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("stage",type=Path)
    parser.add_argument("--reader-cargo-json",type=Path)
    args = parser.parse_args()
    try:
        result = preflight(args.stage,args.reader_cargo_json,os.environ)
    except ValueError as error:
        sys.exit(str(error))
    print(json.dumps(result,sort_keys=True,indent=2))
    sys.exit(int(bool(result["errors"])))
