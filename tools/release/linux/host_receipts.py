"""Record private host-only artifacts. These are ineligible for product inventory."""
import json
import os
from pathlib import Path
import re
import sys

from host_checks import baseline
from host_package import HOST, TARGET, PACKAGE, check_commit, digest, require


def records(root, version, env):
    commit = env["GITHUB_SHA"]
    check_commit(commit)
    run, attempt = int(env["GITHUB_RUN_ID"]), int(env["GITHUB_RUN_ATTEMPT"])
    require(run > 0 and attempt > 0 and env["WITH_IMAGE"] in ("true","false"), "bad run")
    selected = [("host-deb","deb",int(env["DEB_ID"]))]
    if env["WITH_IMAGE"] == "true":
        selected.append(("host-image","AppImage",int(env["IMAGE_ID"])))
    else:
        require(not env.get("IMAGE_ID") and not (root/"host-image").exists(), "unexpected image")
    seen, rows = set(), []
    for dirname, suffix, identifier in selected:
        require(identifier > 0 and identifier not in seen, "duplicate or invalid artifact ID")
        seen.add(identifier)
        directory = root/dirname
        name = f"{PACKAGE}-{version}-x86_64.{suffix}"
        path = directory/name
        require(directory.is_dir() and not directory.is_symlink() and list(directory.iterdir())==[path],
                "missing or extra package")
        require(path.is_file() and not path.is_symlink() and path.stat().st_size, "invalid package")
        rows.append(dict(stage="unsigned-host-cli-only", commit=commit, target=TARGET, version=version,
                         run_id=run, attempt=attempt, artifact_id=identifier, name=name,
                         size=path.stat().st_size, sha256=digest(path)))
    return rows


def verify_downloads(original, downloads, version, env):
    source = records(original,version,env)
    require(downloads.is_dir() and not downloads.is_symlink() and
            {p.name for p in downloads.iterdir()} == ({"host-deb","host-image"} if len(source)==2 else {"host-deb"}),
            "unexpected archive set")
    require(records(downloads,version,env)==source,"downloaded artifact mismatch")
    return source


def attach_checks(root, rows):
    system = baseline()
    programs = None
    for row in rows:
        report = root/(row["name"]+".checks.json")
        require(report.is_file() and not report.is_symlink(), "missing package checks: "+row["name"])
        data = json.loads(report.read_bytes())
        require(all(data[k] == row[k] for k in ("name","commit","version","size","sha256","run_id","attempt"))
                and data["system"] == system, "wrong package or build environment in checks")
        deb = row["name"].endswith(".deb")
        package, checks = data["package"], data["checks"]
        if deb:
            require(package["Package"]==PACKAGE and package["Version"]==row["version"]
                    and package["Architecture"]=="amd64" and package["Depends"], "Debian metadata missing")
        else:
            require(package["type"]==2 and re.fullmatch("[0-9a-f]{64}",package["runtime_sha256"]),
                    "AppImage runtime metadata missing")
        require(checks["cli"]=="passed-without-display" and checks["window"]=="mapped-xvfb"
                and checks["entry"]==("usr/bin/triai-desktop" if deb else "AppRun"),
                "missing Linux launch checks")
        current = checks["programs"]
        require(set(current)=={"triai","triai-desktop"} and
                all(re.fullmatch("[0-9a-f]{64}",p["sha256"]) and "libc.so.6" in p["needed"]
                    and p["glibc_symbols"] and p["highest_glibc"] for p in current.values()),
                "missing Linux dependency checks")
        require(programs is None or programs==current, "Debian and AppImage programs differ")
        programs = current
        row.update(system=system, package=package, checks=checks)


if __name__ == "__main__":
    version = json.loads((HOST/"tauri.conf.json").read_bytes())["version"]
    source = Path(sys.argv[1])
    rows = verify_downloads(source,source/"host-readback",version,os.environ)
    attach_checks(source,rows)
    with (source/"host-receipts.json").open("x",encoding="utf-8") as output:
        json.dump(rows,output,indent=2,sort_keys=True)
    print("Unsigned host and CLI only. Requires Ubuntu 24.04 system libraries.")
    print("```json")
    print(json.dumps(rows,indent=2))
    print("```")
