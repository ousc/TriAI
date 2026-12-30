"""Bind every separately downloaded unsigned archive to its own build record."""
import argparse
import json
import os
import re
from pathlib import Path
import shutil
import sys
import tempfile

from build_identity import bind, check, load
from verify_artifacts import digest, snapshot, validate_rows


def require(ok, message):
    if not ok:
        raise ValueError(message)


def package_event(env):
    """Permit unsigned builds on protected branches or newly created stable tags."""
    if env.get("GITHUB_ACTIONS") != "true" or env.get("GITHUB_REF_PROTECTED") != "true":
        return False
    event = env.get("GITHUB_EVENT_NAME")
    if env.get("GITHUB_REF_TYPE") == "branch":
        return event in {"workflow_dispatch", "schedule"}
    if (event != "push" or env.get("GITHUB_REF_TYPE") != "tag"
            or not re.fullmatch(r"refs/tags/v(?:0|[1-9][0-9]*)(?:\.(?:0|[1-9][0-9]*)){2}",
                                env.get("GITHUB_REF", ""))):
        return False
    payload = json.loads(Path(env["GITHUB_EVENT_PATH"]).read_text(encoding="utf-8"))
    return (payload.get("created") is True and payload.get("deleted") is False
            and payload.get("ref") == env["GITHUB_REF"])


def directory(root, names):
    snapshot(root, folder=True)
    require(root.is_dir() and not root.is_symlink() and {p.name for p in root.iterdir()} == names,
            "unexpected, missing or redirected archive directory entry")


def plan(root, commit, version, run_id, attempt, *, inventory_id=None):
    snapshot(root, folder=True)
    folder = root/"internal"
    directory(folder,{"inventory.json","builds.json"})
    inventory, builds = load(folder/"inventory.json"), load(folder/"builds.json")
    validate_rows(inventory,commit,version)
    bind(inventory,builds,"internal",run_id,attempt)
    require(all(row["artifact_id"] < 2**53 for row in builds), "unsafe artifact ID for JavaScript")
    if inventory_id is not None:
        require(type(inventory_id) is int and 0 < inventory_id < 2**53
                and all(row["artifact_id"] != inventory_id for row in builds),
                "inventory and installer uploads must have separate IDs")
        for row in builds:
            suffix = Path(row["name"]).suffix
            require(row["name"] == f"triai-internal-{version}-{row['target']}{suffix}",
                    "unsigned producer filename mismatch")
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


def collect(root, commit, version, run_id, attempt, *, inventory_id=None):
    builds = plan(root,commit,version,run_id,attempt,inventory_id=inventory_id)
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
            before = snapshot(path)
            require(path.is_file() and not path.is_symlink() and path.stat().st_size==row["size"]
                    and digest(path)==row["sha256"],"artifact content mismatch")
            format_header(path)
            shutil.copyfile(path,target/"installers"/path.name)
            require(snapshot(path) == before, "archive changed during transfer")
        count = check(Path(tmp),"internal",commit,version,run_id,attempt)
        require(plan(root,commit,version,run_id,attempt,inventory_id=inventory_id)==builds,
                "records changed during validation")
        (target/"installers").rename(root/"internal/installers")
    return count


def native_inputs(target, tree, built=None):
    """Use the same pinned OpenSSL and isolated archive checks as the native build."""
    release = Path(__file__).resolve().parent
    sys.path.insert(0, str(release.parent / "ci"))
    from native_deps import check_isolated_archive, check_source, isolation_toolchain
    from resources.inventory import check_native_ssl
    from resources import static_ssl

    require(target in static_ssl.TARGETS and target == os.environ["TARGET"],
            "unexpected static build target")
    require(Path(os.environ["CMAKE_TOOLCHAIN_FILE"]).resolve(strict=True)
            == Path(isolation_toolchain()), "unexpected native toolchain")
    check_source(target, (release.parents[1] / "Cargo.lock").read_text(encoding="utf-8"),
                 tree.read_text(encoding="utf-8"), os.environ)
    approved = release / "resources" / "approved" / target
    staged = Path(os.environ["OPENSSL_DIR"]).resolve(strict=True)
    require(staged == Path(os.environ["OPENSSL_ROOT_DIR"]).resolve(strict=True),
            "inconsistent native OpenSSL roots")
    if target == static_ssl.WINDOWS:
        check_native_ssl(approved, target, staged)
    else:
        prefix = (staged / "include/openssl").resolve(strict=True).parents[1]
        check_native_ssl(approved, target, prefix, staged)
    if built is not None:
        check_isolated_archive(built, target)


if __name__=="__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    if sys.argv[1:2] == ["native-inputs"]:
        parser.add_argument("target")
        parser.add_argument("tree", type=Path)
        parser.add_argument("--built", type=Path)
        native_inputs(**vars(parser.parse_args(sys.argv[2:])))
        sys.exit(0)
    parser.add_argument("command",choices=["plan","collect"])
    parser.add_argument("root",type=Path)
    parser.add_argument("commit")
    parser.add_argument("version")
    parser.add_argument("run_id",type=int)
    parser.add_argument("attempt",type=int)
    parser.add_argument("--inventory-id",type=int)
    args = vars(parser.parse_args())
    if args.pop("command") == "plan":
        for i,row in enumerate(plan(**args)):
            print(f"archive{i}={row['artifact_id']}")
    else:
        print(collect(**args),"unsigned internal artifacts matched by ID. No signing or release.")
