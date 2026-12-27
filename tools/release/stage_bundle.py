"""Prepare an isolated Tauri merge configuration, without executing candidate files."""
import argparse
import json
import os
from pathlib import Path
import re
import shutil
import tempfile

from build_identity import load
from resources import require, regular, stage, verify_resources
from verify_artifacts import check_commit, digest, snapshot

PLATFORMS = {
    "aarch64-apple-darwin":"macos",
    "x86_64-apple-darwin":"macos",
    "x86_64-pc-windows-msvc":"windows",
    "x86_64-unknown-linux-gnu":"linux",
}
PROGRAMS = ("triai","triai-daemon","triai-analyzer")
COMPLETE_PROGRAMS = (*PROGRAMS, "triai-reader", "triai-bootstrap")
ROOT = Path(__file__).resolve().parent


def binary(path, target):
    # Validate the target header before any copy. Loader checks still run on the installed host.
    with path.open("rb") as f:
        header = f.read(64)
        require(len(header)==64, f"short executable: {path.name}")
        if PLATFORMS[target]=="windows":
            require(header[:2]==b"MZ","Windows executable")
            offset = int.from_bytes(header[60:64],"little")
            require(64 <= offset <= path.stat().st_size-24,"PE offset")
            f.seek(offset)
            require(f.read(6)==b"PE\0\0\x64\x86", "MSVC x64 executable")
            return
        require(os.access(path,os.X_OK), "missing executable permission")
        if PLATFORMS[target]=="linux":
            require(header[:6]==b"\x7fELF\x02\x01" and header[18:20]==b"\x3e\x00", "ELF x86_64")
        else:
            cpu = 0x0100000C if target.startswith("aarch64") else 0x01000007
            require(header[:4]==b"\xcf\xfa\xed\xfe" and int.from_bytes(header[4:8],"little")==cpu,
                    "Mach-O target")


def prepare(source, destination, target, commit, version):
    check_commit(commit)
    require(not destination.exists() and not destination.is_symlink(), "stage exists")
    require(source.is_dir() and not source.is_symlink(),"input directory")
    platform = PLATFORMS[target]
    extension = ".exe" if platform == "windows" else ""
    metadata = load(source/"programs.json")
    require(set(metadata)==set(PROGRAMS),"missing or extra program")
    config = load(ROOT/platform/"bundle.json")
    config.update(active=True, externalBin=["staged/bin/"+name for name in PROGRAMS],
                  resources=["staged/assets/**/*","staged/resources.json"])
    resources = load(source/"resources.json")
    with tempfile.TemporaryDirectory(dir=destination.parent) as temp:
        stage_dir = Path(temp)/"staged"
        (stage_dir/"bin").mkdir(parents=True)
        for name in PROGRAMS:
            path = regular(source,"bin/"+name+extension)
            binary(path,target)
            item = metadata[name]
            require(item==dict(target=target,commit=commit,version=version,sha256=digest(path)),
                    f"wrong build for {name}")
            output = stage_dir/"bin"/(name+"-"+target+extension)
            shutil.copy2(path,output)
            require(digest(output)==item["sha256"],"copy changed")
        status = stage(source/"assets",resources,stage_dir/"assets")
        (stage_dir/"resources.json").write_text(json.dumps(resources,sort_keys=True),encoding="utf-8")
        (stage_dir/"bundle.json").write_text(json.dumps(dict(version=version,bundle=config),
                                                        sort_keys=True),encoding="utf-8")
        require(destination.name == "staged", "expected a staged directory under src-tauri")
        stage_dir.rename(destination)
    return status


def _stage_snapshot(root, files):
    """Walk only the expected directory tree. Reject even empty extra directories."""
    children = {"": set()}
    for name in files:
        parent = ""
        parts = name.split("/")
        for index, part in enumerate(parts):
            require(part not in ("", ".", "..") and ":" not in part and "\\" not in part,
                    "invalid stage path")
            children[parent].add(part)
            parent = f"{parent}/{part}" if parent else part
            if index + 1 < len(parts):
                children.setdefault(parent, set())
    require(files.isdisjoint(children), "overlapping stage entries")
    identities = {}
    for rel, names in children.items():
        directory = root / rel
        identities[rel] = snapshot(directory, folder=True)
        require({item.name for item in directory.iterdir()} == names, "incomplete or extra stage entries")
    for name in files:
        path = root / name
        identities[name] = snapshot(path)
        require(path.stat().st_nlink == 1, "hard-linked stage file")
    return identities


def verify_complete(destination, target, commit, version, programs, resources):
    """Check the final five sidecars against pre-copy build records and reviewed resources."""
    check_commit(commit)
    require(target in PLATFORMS and destination.name == "staged", "unexpected stage or target")
    require(isinstance(version, str) and re.fullmatch(
        r"[0-9]+\.[0-9]+\.[0-9]+(?:-[\w.-]+)?(?:\+[\w.-]+)?", version, re.ASCII),
        "invalid build version")
    require(isinstance(programs, dict) and set(programs) == set(COMPLETE_PROGRAMS),
            "missing or extra program identity")
    require(isinstance(resources, list) and resources, "missing approved resources")
    platform = PLATFORMS[target]
    ext = ".exe" if platform == "windows" else ""
    outputs = {name: f"bin/{name}-{target}{ext}" for name in COMPLETE_PROGRAMS}
    files = {"bundle.json", "internal.json", "resources.json", *outputs.values()}
    for entry in resources:
        require(isinstance(entry, dict), "invalid resource")
        for field in ("path", "license"):
            require(isinstance(entry.get(field), str), "invalid resource path")
            files.add("assets/" + entry[field])
    before = _stage_snapshot(destination, files)

    # Rebuild the expected merge configs independently. Neither staged JSON
    # file is authoritative for paths, target format or additional permissions.
    expected = load(ROOT / platform / "bundle.json")
    for filename, names in (("bundle.json", PROGRAMS), ("internal.json", COMPLETE_PROGRAMS)):
        bundle = dict(expected, active=True, externalBin=["staged/bin/" + n for n in names],
                      resources=["staged/assets/**/*", "staged/resources.json"])
        observed = load(destination / filename)
        require(json.dumps(observed, sort_keys=True) ==
                json.dumps(dict(version=version, bundle=bundle), sort_keys=True),
                "changed bundle configuration: " + filename)

    hashes = {}
    for name, rel in outputs.items():
        path = destination / rel
        binary(path, target)
        require(platform == "windows" or path.stat().st_mode & 0o6022 == 0,
                "unsafe executable permissions: " + name)
        sha = digest(path)
        require(programs[name] == dict(target=target, commit=commit, version=version, sha256=sha),
                "wrong staged program identity: " + name)
        require(sha not in hashes.values(), "reused staged executable")
        hashes[name] = sha

    entries = load(destination / "resources.json")
    require(json.dumps(entries, sort_keys=True) == json.dumps(resources, sort_keys=True),
            "staged resources differ from approval")
    verify_resources(destination / "assets", entries)
    require(before == _stage_snapshot(destination, files), "stage changed during verification")
    return hashes


if __name__=="__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("source",type=Path)
    parser.add_argument("destination",type=Path)
    parser.add_argument("target",choices=PLATFORMS)
    parser.add_argument("commit")
    parser.add_argument("version")
    print(prepare(**vars(parser.parse_args())))
