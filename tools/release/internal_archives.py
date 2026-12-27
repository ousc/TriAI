"""Bind every separately downloaded unsigned archive to its own build record."""
import argparse
import os
from pathlib import Path
import shutil
import tempfile

from build_identity import bind, check, load
from verify_artifacts import digest, validate_rows


def require(ok, message):
    if not ok:
        raise ValueError(message)


def directory(root, names):
    require(root.is_dir() and not root.is_symlink() and {p.name for p in root.iterdir()} == names,
            "unexpected, missing or redirected archive directory entry")


def plan(root, commit, version, run_id, attempt):
    folder = root/"internal"
    directory(folder,{"inventory.json","builds.json"})
    inventory, builds = load(folder/"inventory.json"), load(folder/"builds.json")
    validate_rows(inventory,commit,version)
    bind(inventory,builds,"internal",run_id,attempt)
    require(all(row["artifact_id"] < 2**53 for row in builds), "unsafe artifact ID for JavaScript")
    return sorted(builds,key=lambda row:row["artifact_id"])


def format_header(path):
    # Reject wrong containers before archiving. Architecture and install checks
    # for nested programs still belong to native target jobs.
    with path.open("rb") as stream:
        header = stream.read(64)
        require(len(header)==64, "truncated installer")
        if path.suffix == ".deb":
            valid = header.startswith(b"!<arch>\ndebian-binary")
        elif path.suffix == ".AppImage":
            valid = (header[:6]==b"\x7fELF\x02\x01" and header[8:11]==b"AI\x02"
                     and header[18:20]==b"\x3e\x00" and header[16:18] in (b"\x02\0",b"\x03\0"))
        elif path.suffix == ".exe":
            offset = int.from_bytes(header[60:64],"little")
            require(64 <= offset <= path.stat().st_size-24,"bad PE header offset")
            stream.seek(offset)
            # NSIS may use a 32-bit bootstrapper for a 64-bit payload.
            valid = header[:2]==b"MZ" and stream.read(6) in (b"PE\0\0\x4c\x01",b"PE\0\0\x64\x86")
        elif path.suffix == ".dmg":
            require(path.stat().st_size>512,"truncated DMG")
            stream.seek(-512,os.SEEK_END)
            valid = stream.read(4)==b"koly"
        else:
            valid = False
        require(valid, "incorrect installer container")


def collect(root, commit, version, run_id, attempt):
    builds = plan(root,commit,version,run_id,attempt)
    downloads = root/"by-id"
    directory(downloads,{str(r["artifact_id"]) for r in builds})
    with tempfile.TemporaryDirectory(dir=root) as tmp:
        target = Path(tmp)/"internal"
        target.mkdir()
        for name in ("inventory.json","builds.json"):
            shutil.copyfile(root/"internal"/name,target/name)
        (target/"installers").mkdir()
        for row in builds:
            folder = downloads/str(row["artifact_id"])
            directory(folder,{row["name"]})
            path = folder/row["name"]
            require(path.is_file() and not path.is_symlink() and path.stat().st_size==row["size"]
                    and digest(path)==row["sha256"],"artifact content mismatch")
            format_header(path)
            shutil.copyfile(path,target/"installers"/path.name)
        count = check(Path(tmp),"internal",commit,version,run_id,attempt)
        require(plan(root,commit,version,run_id,attempt)==builds,"records changed during validation")
        (target/"installers").rename(root/"internal/installers")
    return count


if __name__=="__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("command",choices=["plan","collect"])
    parser.add_argument("root",type=Path)
    parser.add_argument("commit")
    parser.add_argument("version")
    parser.add_argument("run_id",type=int)
    parser.add_argument("attempt",type=int)
    args = vars(parser.parse_args())
    if args.pop("command") == "plan":
        for i,row in enumerate(plan(**args)):
            print(f"archive{i}={row['artifact_id']}")
    else:
        print(collect(**args),"unsigned internal artifacts matched by ID. No signing or release.")
