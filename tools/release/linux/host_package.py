"""Build and re-open private Ubuntu 24.04 host + CLI packages, never product installers."""
import argparse
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from stage_bundle import binary, require
from verify_artifacts import digest, check_commit
from host_checks import baseline, cli, runtime_requirements, validate_libs

TARGET = "x86_64-unknown-linux-gnu"
ROOT = Path(__file__).resolve().parents[3]
HOST = ROOT/"apps/desktop/src-tauri"
sys.path.insert(0,str(HOST/"checks"))
from offline import policy, read, resources
PACKAGE = "triai-host-internal"
SKILL = ROOT/"integrations/skills/triai"
SKILL_FILES = ("SKILL.md","references/queries.json")
SKILL_DEST = Path("usr/share/triai/skills/triai")
DESKTOP = """[Desktop Entry]
Type=Application
Name=triAI (Internal Host)
Exec=triai-desktop
Icon=triai-host-internal
Terminal=false
Categories=Development;
"""
LAUNCH = """#!/bin/sh
set -eu
here=$(dirname "$(readlink -f "$0")")
if [ "${1:-}" = "--cli" ]; then
  shift
  exec "$here/usr/bin/triai" "$@"
fi
exec "$here/usr/bin/triai-desktop" "$@"
"""


def checked(path):
    require(path.is_file() and not path.is_symlink(), "missing binary")
    binary(path, TARGET)
    return digest(path)


def release_assets(receipt, production):
    report = read(receipt)
    smoke = checked(receipt.parent/"smoke-host")
    require(report["webview"]=="ready" and report["binary_sha256"]==smoke and
            smoke!=production and checked(receipt.parent/"production-host")==production,
            "missing isolated WebView run or wrong production executable")
    # desktop-linux.yml moves dist out of the project before running the smoke build.
    candidates = list(receipt.parent.glob("desktop.*/assets"))
    require(len(candidates)==1 and not candidates[0].parent.is_symlink(),"ambiguous production distribution")
    assets = resources(candidates[0])
    require(assets==report["resources"],"WebView resources changed")
    return assets


def inputs(version, commit, receipt):
    check_commit(commit)
    require(re.fullmatch(r"[0-9]+\.[0-9]+\.[0-9]+",version), "invalid host version")
    require(version == json.loads((HOST/"tauri.conf.json").read_bytes())["version"], "wrong host version")
    programs = {"triai-desktop":HOST/"target/release/triai-desktop","triai":ROOT/"target/release/triai"}
    policy(HOST)
    hashes = {name:checked(path) for name,path in programs.items()}
    assets = release_assets(receipt,hashes["triai-desktop"])
    return programs, hashes, assets


def copy(source, output, mode):
    require(source.is_file() and not source.is_symlink() and source.stat().st_size,"missing or redirected input")
    output.parent.mkdir(parents=True, exist_ok=True)
    shutil.copyfile(source,output)
    output.chmod(mode)


def contents(tree, programs, manifest):
    for name, path in programs.items():
        copy(path, tree/"usr/bin"/name, 0o755)
    icon = tree/"usr/share/icons/hicolor/64x64/apps"/(PACKAGE+".png")
    copy(HOST/"generated/icon.png",icon,0o644)
    desktop = tree/"usr/share/applications"/(PACKAGE+".desktop")
    desktop.parent.mkdir(parents=True)
    desktop.write_text(DESKTOP)
    docs = tree/"usr/share/doc"/PACKAGE
    copy(ROOT/"LICENSE",docs/"copyright",0o644)
    for name in SKILL_FILES:
        copy(SKILL/name,tree/SKILL_DEST/name,0o644)
    (docs/"scope.json").write_text(json.dumps(manifest,sort_keys=True))
    (docs/"scope.json").chmod(0o644)
    desktop.chmod(0o644)
    return icon, desktop


def dependencies(tree):
    # Resolve actual direct dependencies from the two built ELF files and Ubuntu symbols.
    with tempfile.TemporaryDirectory() as temp:
        meta = Path(temp)/"debian"
        meta.mkdir()
        (meta/"control").write_text(f"Source: {PACKAGE}\nSection: utils\nPriority: optional\n"
            f"Maintainer: triAI\n\nPackage: {PACKAGE}\nArchitecture: amd64\nDescription: Internal host\n")
        line = subprocess.check_output(["dpkg-shlibdeps","-O","-e"+str(tree/"usr/bin/triai-desktop"),
            "-e"+str(tree/"usr/bin/triai")],cwd=temp,text=True).strip()
    require(line.startswith("shlibs:Depends=") and "\n" not in line,"invalid system dependencies")
    deps = line.split("=",1)[1]
    require("libc6" in deps and "libwebkit2gtk-4.1-0" in deps and "libgtk-3-0" in deps,
            "incomplete Debian dependencies")
    return deps


def deb(tree, out, extracted, version):
    deps = dependencies(tree)
    control = tree/"DEBIAN/control"
    control.parent.mkdir(mode=0o755)
    control.write_text(f"""Package: {PACKAGE}
Version: {version}
Architecture: amd64
Maintainer: triAI
Depends: {deps}
Description: triAI unsigned internal WebView and CLI checks only
""")
    subprocess.run(["dpkg-deb","--root-owner-group","--build",tree,out],check=True)
    metadata = {}
    for field, expected in [("Version",version),("Architecture","amd64"),("Package",PACKAGE),("Depends",deps)]:
        actual = subprocess.check_output(["dpkg-deb","-f",out,field],text=True).strip()
        require(actual == expected,"wrong Debian "+field)
        metadata[field] = actual
    subprocess.run(["dpkg-deb","-x",out,extracted],check=True)
    return metadata


def appimage(tree, out, extracted, icon, desktop, runtime, sha):
    require(runtime and re.fullmatch("[a-f0-9]{64}",sha or "") and
            runtime.is_file() and not runtime.is_symlink() and digest(runtime)==sha,
            "unapproved type-2 runtime")
    with runtime.open("rb") as stream:
        require(stream.read(11)[8:11] == b"AI\x02","expected type-2 runtime")
    for path in (icon,desktop):
        copy(path,tree/path.name,0o644)
    copy(icon,tree/".DirIcon",0o644)
    (tree/"AppRun").write_text(LAUNCH)
    (tree/"AppRun").chmod(0o755)
    payload = tree.parent/"payload.squashfs"
    subprocess.run(["mksquashfs",tree,payload,"-noappend","-all-root","-no-progress",
                    "-processors","2","-comp","gzip"],check=True)
    with out.open("xb") as target:
        for part in (runtime,payload):
            with part.open("rb") as src:
                shutil.copyfileobj(src,target)
    out.chmod(0o755)
    checked(out)
    subprocess.run([out,"--appimage-extract"],cwd=tree.parent,env={"PATH":"/usr/bin:/bin"},
                   stdout=subprocess.DEVNULL,check=True,timeout=90)
    require(extracted.is_dir() and (extracted/"AppRun").read_text()==LAUNCH,"invalid AppDir")


def check_payload(extracted, manifest, image):
    require(not extracted.is_symlink() and extracted.is_dir(),"invalid extraction root")
    docs = extracted/"usr/share/doc"/PACKAGE
    desktop = extracted/"usr/share/applications"/(PACKAGE+".desktop")
    icon = extracted/"usr/share/icons/hicolor/64x64/apps"/(PACKAGE+".png")
    files = {docs/"scope.json",docs/"copyright",desktop,icon}
    files.update(extracted/SKILL_DEST/n for n in SKILL_FILES)
    executables = {extracted/"usr/bin"/n for n in ("triai-desktop","triai")}
    if image:
        files.update([extracted/desktop.name,extracted/icon.name,extracted/".DirIcon"])
        executables.add(extracted/"AppRun")
    actual = set()
    for item in extracted.rglob("*"):
        require(not item.is_symlink() and (item.is_file() or item.is_dir()),"redirected or special payload")
        if item.is_file():
            require(item.stat().st_nlink==1 and item.stat().st_mode & 0o7777 ==
                    (0o755 if item in executables else 0o644),
                    "unexpected packaged permissions: "+str(item.relative_to(extracted)))
            actual.add(item)
    require(actual==files|executables,"missing or extra package content")
    require((docs/"scope.json").read_bytes()==json.dumps(manifest,sort_keys=True).encode(),"wrong package identity")
    require(digest(docs/"copyright")==digest(ROOT/"LICENSE") and desktop.read_text()==DESKTOP and
            digest(icon)==digest(HOST/"generated/icon.png"),"invalid desktop resources")
    for name in SKILL_FILES:
        require(digest(extracted/SKILL_DEST/name)==manifest["skill"][name]==digest(SKILL/name),
                "packaged skill changed")
    if image:
        require((extracted/"AppRun").read_text()==LAUNCH and (extracted/desktop.name).read_text()==DESKTOP
                and all(digest(extracted/n)==digest(icon) for n in (icon.name,".DirIcon")),"AppImage startup")


def accept(extracted, manifest, image):
    check_payload(extracted,manifest,image)
    programs = {}
    for name, sha in manifest["programs"].items():
        program = extracted/"usr/bin"/name
        require(checked(program)==sha, "changed package payload")
        programs[name] = dict(runtime_requirements(program),sha256=sha)
        dynamic = subprocess.check_output(["/usr/bin/readelf","-W","-d",program],env={},text=True)
        libs = subprocess.check_output(["/lib64/ld-linux-x86-64.so.2","--list",program],env={},text=True)
        validate_libs(dynamic,libs,name=="triai-desktop")
    command = [extracted/"AppRun","--cli"] if (extracted/"AppRun").exists() else [extracted/"usr/bin/triai"]
    cli(command,manifest,ROOT/"fixtures/packages/minimal.json")
    gui = extracted/"AppRun" if (extracted/"AppRun").exists() else extracted/"usr/bin/triai-desktop"
    with tempfile.TemporaryDirectory() as home:
        subprocess.run(["sudo","-n","/usr/bin/unshare","--net","--","/usr/bin/setpriv",
                        f"--reuid={os.getuid()}",f"--regid={os.getgid()}","--init-groups",
                        "/usr/bin/env","-i","HOME="+home,"PATH=/usr/bin:/bin","LANG=C.UTF-8",
                        "GDK_BACKEND=x11","LIBGL_ALWAYS_SOFTWARE=1","/usr/bin/dbus-run-session",
                        "--","/usr/bin/xvfb-run","-a","/usr/bin/python3","-B",
                        Path(__file__).resolve().with_name("check_window.py"),gui],check=True,timeout=60)
    return dict(programs=programs,cli="passed-without-display",window="mapped-xvfb",
                entry="AppRun" if image else "usr/bin/triai-desktop")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("format",choices=["deb","AppImage"])
    parser.add_argument("destination",type=Path)
    parser.add_argument("receipt",type=Path)
    parser.add_argument("--runtime",type=Path)
    args = parser.parse_args()
    require(os.environ.get("GITHUB_ACTIONS")=="true" and os.environ.get("RUNNER_OS")=="Linux"
            and os.environ.get("GITHUB_REF_PROTECTED")=="true" and os.geteuid()!=0,
            "controlled Linux CI only")
    commit = os.environ["GITHUB_SHA"]
    require(subprocess.check_output(["git","rev-parse","HEAD"],text=True).strip()==commit,"wrong checkout")
    system = baseline()
    version = json.loads((HOST/"tauri.conf.json").read_bytes())["version"]
    programs, hashes, assets = inputs(version,commit,args.receipt)
    manifest = dict(scope="internal-host-cli-only",signed=False,version=version,commit=commit,target=TARGET,
                    programs=hashes,webview_resources=assets,
                    skill={n:digest(SKILL/n) for n in SKILL_FILES},
                    run_id=int(os.environ["GITHUB_RUN_ID"]),attempt=int(os.environ["GITHUB_RUN_ATTEMPT"]))
    dest = args.destination.absolute()
    dest.mkdir(mode=0o700)
    out = dest/f"{PACKAGE}-{version}-x86_64.{args.format}"
    with tempfile.TemporaryDirectory(dir=dest.parent) as tmp:
        tree = Path(tmp)/"tree"
        icon, desktop = contents(tree,programs,manifest)
        extracted = Path(tmp)/"squashfs-root"
        if args.format=="deb":
            package = deb(tree,out,extracted,version)
        else:
            appimage(tree,out,extracted,icon,desktop,args.runtime,os.environ.get("RUNTIME_SHA256"))
            package = dict(type=2,runtime_sha256=os.environ["RUNTIME_SHA256"])
        checks = accept(extracted,manifest,args.format=="AppImage")
    report = dict(name=out.name,sha256=digest(out),size=out.stat().st_size,
                  commit=commit,version=version,run_id=manifest["run_id"],attempt=manifest["attempt"],
                  system=system,package=package,checks=checks)
    # Keep the package directories single-file. Attach the evidence only
    # after host_receipts has compared the downloaded artifact bytes.
    with (dest.parent/(out.name+".checks.json")).open("x",encoding="utf-8") as output:
        json.dump(report,output,sort_keys=True)
    print(json.dumps({**manifest,**report}))


if __name__ == "__main__":
    main()
