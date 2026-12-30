"""Build one native installer. No publishing, release tokens, or signing credentials."""
import json
import os
from pathlib import Path
import platform
import re
import subprocess
import sys
import tempfile
from types import SimpleNamespace

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
sys.path.insert(0, str(HERE))
from resources import require
from verify_artifacts import check_commit, digest, snapshot, unique_object

TARGETS = {
    "x86_64-unknown-linux-gnu": ("Linux", "deb"),
    "x86_64-pc-windows-msvc": ("Windows", "exe"),
    "aarch64-apple-darwin": ("Darwin", "dmg"),
    "x86_64-apple-darwin": ("Darwin", "dmg"),
}


def read(path):
    return json.loads(path.read_bytes(), object_pairs_hook=unique_object)


def check_source(target, commit, pin):
    check_commit(commit)
    event = (os.environ["GITHUB_EVENT_NAME"], os.environ["GITHUB_REF"])
    require(platform.system() == TARGETS[target][0] and os.environ["GITHUB_ACTIONS"] == "true"
            and event in {("workflow_dispatch", "refs/heads/main"), ("push", "refs/tags/v0.1.0")},
            "expected a native main dispatch or the desktop release tag")
    require(not any(key.upper().startswith(("TRIAI_INSTALLED_", "TRIAI_LOCAL_", "TRIAI_MAC_",
                                             "TRIAI_VALIDATION_", "TRIAI_SIGNING_", "TAURI_SIGNING_"))
                    or key in {"TRIAI_INITIAL_HOST", "TAURI_CONFIG", "TRIAI_READER_PROBE"}
                    for key in os.environ), "unexpected build override")
    require(os.environ.get("TRIAI_COMMIT", commit) == commit
            and subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=ROOT, text=True).strip() == commit,
            "unexpected commit")
    require("host: " + target in subprocess.check_output(["rustc", "-vV"], text=True).splitlines(),
            "unexpected Rust toolchain host")
    version = read(ROOT / "apps/desktop/package.json")["version"]
    require(version == read(ROOT / "apps/desktop/src-tauri/tauri.conf.json")["version"]
            and re.fullmatch(r"[0-9]+\.[0-9]+\.[0-9]+", version)
            and re.fullmatch("[0-9a-f]{64}", pin), "invalid application version or resource pin")
    if event[0] == "push":
        require(event[1] == f"refs/tags/v{version}", "tag and application version differ")
    return version


def build(work, temp, target, commit, pin, version):
    assets = temp / "resources" / target
    if target.endswith("-darwin"):
        from macos import verify_package as mac
        mac._native(target)
        return mac.package(work, target, commit, assets, pin, distribution=True)
    if target.endswith("-msvc"):
        from windows import verify_package as win
        expected = win.assemble(work, assets, version, distribution=True)
        installer, checksum = win.package(work, expected, commit, version, distribution=True)
        require(digest(installer) == checksum, "installer changed after NSIS verification")
        return installer

    from linux import verify_package as linux
    require(os.geteuid() != 0, "use an unprivileged builder")
    linux.baseline()
    args = SimpleNamespace(commit=commit, grammar_sha256=os.environ["GRAMMAR_PIN"])
    tree = work / "payload"
    scope = linux.stage(temp / "client", tree, args, distribution=(assets, pin))
    require(scope["version"] == version, "different desktop and Debian versions")
    expected = linux.tree_inventory(tree)
    package = work / "triai.deb"
    linux.deb(tree, package, work / "deb", version, distribution=True)
    linux.accept(work / "deb", expected, scope, False)
    return package


def main():
    target = os.environ["TARGET"]
    commit = os.environ["GITHUB_SHA"]
    pin = os.environ["DISTRIBUTION_PIN"]
    version = check_source(target, commit, pin)
    temp = Path(os.environ["RUNNER_TEMP"]).resolve(strict=True)
    snapshot(temp, folder=True)
    os.umask(0o022)
    with tempfile.TemporaryDirectory(dir=temp, prefix="native-") as folder:
        installer = build(Path(folder), temp, target, commit, pin, version)
        require(snapshot(installer)[2] > 0, "empty installer")
        checksum = digest(installer)
        dest = temp / "distribution"
        dest.mkdir()
        name = f"TriAI-{version}-{target}.{TARGETS[target][1]}"
        installer.rename(dest / name)
        require(digest(dest / name) == checksum, "changed staged installer")
        (dest / (name + ".sha256")).write_bytes(f"{checksum}  {name}\n".encode("ascii"))
        print(name, checksum)
        with open(os.environ["GITHUB_STEP_SUMMARY"], "a", encoding="utf-8") as summary:
            print(f"- `{name}` · `{checksum}`\n- Commit `{commit}` · Resources `{pin}`", file=summary)


if __name__ == "__main__":
    main()
