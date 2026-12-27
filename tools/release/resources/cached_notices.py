"""Read pinned Cargo archives without extraction, network access or license approval."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import sys
import tarfile

from inventory import TARGETS, digest, encode, inventory, nested_license, regular, require, snapshot, tomllib
from verify_artifacts import unique_object

NOTICE = re.compile(r"(?:licen[sc]es?|notices?|copying|copyright)(?:[._-].+)?", re.I)
VCS = ".cargo_vcs_info.json"
NATIVE_BUILD = "lbug-src/CMakeLists.txt"


def read_archive(name, pin):
    crate = name + "-" + pin["version"]
    cache = Path(os.environ.get("CARGO_HOME", Path.home() / ".cargo")) / "registry/cache"
    matches = list(cache.glob("index.crates.io-*/" + crate + ".crate"))
    require(len(matches) == 1, "expected one local crates.io archive for " + crate)
    archive = regular(cache, matches[0].relative_to(cache).as_posix())
    before = snapshot(archive)
    require(digest(archive) == pin["archive_sha256"], "wrong Cargo archive for " + crate)
    records = {}
    vendors = set()
    remaining = 32 * 1024 * 1024
    with tarfile.open(archive, "r|gz") as source:
        for entry in source:
            if entry.isdir():
                continue
            parts = entry.name.split("/")
            require(parts[0] == crate and len(parts) > 1 and entry.isfile()
                    and not any(p in ("", ".", "..") or "\\" in p for p in parts),
                    "unexpected Cargo member in " + crate)
            path = "/".join(parts[1:])
            if parts[1:3] == ["lbug-src", "third_party"] and len(parts) > 4:
                vendors.add(parts[3])
            if (path not in ("Cargo.toml", VCS, NATIVE_BUILD)
                    and not NOTICE.fullmatch(parts[-1]) and not nested_license(path)):
                continue
            require(path not in records and 0 < entry.size <= remaining, "bad notice: " + path)
            with source.extractfile(entry) as stream:
                text = stream.read()
            require(len(text) == entry.size and text.decode("utf-8").strip(), "empty notice: " + path)
            records[path] = text
            remaining -= len(text)
    require(before == snapshot(archive) and "Cargo.toml" in records, "archive changed: " + crate)
    package = tomllib.loads(records.pop("Cargo.toml").decode("utf-8"))["package"]
    require(package["name"] == name and package["version"] == pin["version"], "crate identity mismatch")
    require(VCS in records, "missing Cargo source revision: " + crate)
    vcs = json.loads(records.pop(VCS), object_pairs_hook=unique_object)
    git = vcs["git"]
    require(re.fullmatch(r"[0-9a-f]{40}", git["sha1"]) and type(git.get("dirty", False)) is bool,
            "incorrect Cargo source revision: " + crate)
    info = dict(version=pin["version"], archive_sha256=pin["archive_sha256"],
                source=f"https://crates.io/api/v1/crates/{name}/{pin['version']}/download",
                repository=package.get("repository"), declared_license=package.get("license"),
                commit=git["sha1"], dirty=git.get("dirty", False), crate_path=vcs["path_in_vcs"],
                root_license_present=any("/" not in p and p.lower().startswith(("licen", "copying"))
                                         for p in records),
                vendor_directories=sorted(vendors))
    if name == "lbug":
        require(NATIVE_BUILD in records, "missing embedded Ladybug build description")
        build = records.pop(NATIVE_BUILD).decode("utf-8")
        versions = re.findall(r"(?mi)^project\(Lbug\s+VERSION\s+([0-9.]+)\s+", build)
        require(versions == [pin["version"]], "embedded Ladybug version mismatch")
        info["embedded_version"] = versions[0]
    info["notices"] = {p: hashlib.sha256(data).hexdigest() for p, data in records.items()}
    return info, records


def collect(inputs):
    groups = {"native": {"lbug": inputs["native"]}, "runtime": inputs["parser_runtime"]}
    report = {}
    texts = {}
    for group, pins in groups.items():
        texts[group] = {}
        for name, pin in pins.items():
            report[name], files = read_archive(name, pin)
            for path, data in sorted(files.items()):
                texts[group][name + "-" + pin["version"] + "/" + path] = data
    return report, texts


def check_texts(expected, notice):
    # Approval binds exact bytes. Permit platform line endings in the comparison only.
    actual = notice.replace(b"\r\n", b"\n")
    for path, data in expected.items():
        require(data.replace(b"\r\n", b"\n").strip() in actual, "missing archived notice: " + path)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("target", choices=TARGETS)
    parser.add_argument("--texts", choices=("native", "runtime"))
    args = parser.parse_args()
    report, groups = collect(inventory(args.target))
    if args.texts:
        for path, data in groups[args.texts].items():
            sys.stdout.buffer.write(path.encode() + b"\n\n" + data + b"\n\n")
    else:
        sys.stdout.buffer.write(encode(report))
