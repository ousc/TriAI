"""Internal Linux service pair only. Never substitute this archive for an installer."""
import argparse
import hashlib
import io
import json
import os
from pathlib import Path
import sys
import tarfile

from pair_preflight import CPP, PURE, require, sha

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from verify_artifacts import check_commit, unique_object

ROOT = Path(__file__).resolve().parents[3]
PROGRAMS = ("triai-daemon","triai-reader")
ARCHIVE = "unsigned-linux-service-pair.tar.gz"
SCOPE = "unsigned-linux-service-pair-only"


def evidence(stage, static, dynamic, ipc):
    require(not stage.is_symlink() and stage.is_dir() and
            {p.name for p in stage.iterdir()}==set(PROGRAMS), "unexpected service stage")
    require(static.get("static_only") is True and static.get("errors")==[] and
            static.get("reader_build")=="matched" and set(static["programs"])==set(PROGRAMS),
            "missing separate reader build or failed ABI preflight")
    hashes = {}
    for name in PROGRAMS:
        path = stage/name
        row = static["programs"][name]
        require(path.is_file() and not path.is_symlink() and path.stat().st_mode & 0o7777 == 0o755
                and row["compatible"] is True and sha(path)==row["sha256"], "changed staged "+name)
        hashes[name] = row["sha256"]
    require(len(set(hashes.values()))==2,"identical service and reader")
    reader = set(static["programs"]["triai-reader"]["closure"])
    require("libc.so.6" in reader and reader <= PURE,"reader has a native dependency")
    needed = static["programs"]["triai-daemon"]["needed"][CPP]
    require(needed and set(needed)==set(dynamic["required"]) and
            sum(line.strip().startswith(CPP+" => ") for line in dynamic["loaded"])==1,
            "missing or mismatched loaded C++ ABI")
    require(CPP in static["programs"]["triai-daemon"]["closure"] and
            dynamic["binary"]=="triai-daemon" and dynamic["sha256"]==hashes["triai-daemon"] and
            dynamic["runtime_sha256"]==static["libraries"][CPP]["sha256"] and
            dynamic["runtime"]==static["libraries"][CPP]["path"], "daemon or C++ runtime mismatch")
    require(type(ipc.get("pages")) is int and
            ipc==dict(pair_sha256=hashes,pages=2,missing_reader="INTERNAL",reuse="BAD_CURSOR"),
            "IPC evidence does not match the pair")
    return hashes


def identity(root, env):
    try:
        import tomllib
    except ModuleNotFoundError:
        import tomli as tomllib
    require(env.get("GITHUB_ACTIONS")=="true" and env.get("GITHUB_REF_PROTECTED")=="true" and
            env.get("RUNNER_OS")=="Linux", "requires protected Linux CI")
    check_commit(env["GITHUB_SHA"])
    run, attempt = int(env["GITHUB_RUN_ID"]), int(env["GITHUB_RUN_ATTEMPT"])
    require(run>0 and attempt>0,"wrong run")
    files = ("pair-static.json","pair-dynamic.json","pair-ipc.json")
    require(all((root/name).is_file() and not (root/name).is_symlink() for name in files),
            "missing or redirected service evidence")
    reports = [json.loads((root/name).read_bytes(),object_pairs_hook=unique_object) for name in files]
    hashes = evidence(root/"pair",*reports)
    version = tomllib.loads((ROOT/"Cargo.toml").read_text(encoding="utf-8"))["workspace"]["package"]["version"]
    require(version==json.loads((ROOT/"apps/desktop/src-tauri/tauri.conf.json").read_bytes())["version"],
            "workspace and host versions differ")
    return dict(scope=SCOPE,commit=env["GITHUB_SHA"],version=version,run_id=run,attempt=attempt,
                target="x86_64-unknown-linux-gnu",programs=hashes,lock_sha256=sha(ROOT/"Cargo.lock"),
                evidence={name:sha(root/name) for name in files})


def contents(root, manifest):
    return {**{name:root/"pair"/name for name in PROGRAMS},
            **{name:root/name for name in manifest["evidence"]}}


def create(root, manifest):
    with tarfile.open(root/ARCHIVE,"x:gz") as archive:
        for name,path in contents(root,manifest).items():
            archive.add(path,arcname=name,recursive=False)
        raw = json.dumps(manifest,sort_keys=True).encode()
        info = tarfile.TarInfo("service.json")
        info.size = len(raw)
        archive.addfile(info,io.BytesIO(raw))


def verify(path, manifest):
    expected = {**manifest["programs"],**manifest["evidence"],
                "service.json":hashlib.sha256(json.dumps(manifest,sort_keys=True).encode()).hexdigest()}
    require(path.is_file() and not path.is_symlink(),"missing service archive")
    with tarfile.open(path,"r:gz") as archive:
        for member in archive:
            require(member.isfile() and member.name in expected,"unexpected or duplicate archive member")
            if member.name in PROGRAMS:
                require(member.mode & 0o7777 == 0o755,"wrong service executable mode")
            file_hash = hashlib.sha256()
            with archive.extractfile(member) as source:
                for chunk in iter(lambda:source.read(1024*1024),b""):
                    file_hash.update(chunk)
            require(file_hash.hexdigest()==expected.pop(member.name),"service archive content mismatch")
    require(not expected,"missing service archive member")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("action",choices=("pack","readback"))
    parser.add_argument("root",type=Path)
    args = parser.parse_args()
    manifest = identity(args.root,os.environ)
    if args.action=="pack":
        create(args.root,manifest)
        verify(args.root/ARCHIVE,manifest)
    else:
        directory = args.root/"pair-readback"
        require(not directory.is_symlink() and list(directory.iterdir())==[directory/ARCHIVE],
                "unexpected service download")
        downloaded = directory/ARCHIVE
        require(sha(downloaded)==sha(args.root/ARCHIVE),"download differs from accepted archive")
        verify(downloaded,manifest)
        identifier = int(os.environ["SERVICE_ARTIFACT_ID"])
        require(identifier>0,"invalid service artifact ID")
        print(json.dumps(dict(manifest,artifact_id=identifier,name=ARCHIVE,
                              size=downloaded.stat().st_size,sha256=sha(downloaded)),sort_keys=True))
