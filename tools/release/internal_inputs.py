"""Consume a protected service input. No cross-run token or URL.

TRIAI_SERVICE_APPROVALS is a controller-owned JSON map by native target. Each
entry pins repository_id, commit, version, target, size, sha256, issued_at and
expires_at independently of the upload. Size and SHA-256 cover the approved
inner ZIP bytes. The upstream caller renames that file without repacking it
to service-input-RUN_ID-ATTEMPT-TARGET.zip, uploads it alone and passes the
upload ID as a decimal string in service_artifact_ids keyed by native target.
IDs only locate files in the current run. Never take approval from the caller.
Omit both entries when using the independent provisioned directory.

For a Windows manual or scheduled build without a locator, approval may
instead include archive_commit (a different full Git commit in this repo),
redistributable=true and non_sensitive=true. Only the regular top-level
service-input-x86_64-pc-windows-msvc.zip data blob is accepted. The ordinary
commit field remains the product commit. Never supply a Mac executable here.
"""
import argparse
from contextlib import contextmanager
import json
import os
from pathlib import Path
import re
import shutil
import stat
import subprocess
import sys
import tempfile
import time
import zipfile

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
from internal_archives import directory, require
from internal_build import REPO, identity
from verify_artifacts import digest, snapshot, unique_object

WINDOWS = "x86_64-pc-windows-msvc"
MAC = {"x86_64-apple-darwin", "aarch64-apple-darwin"}
MAC_FILES = {"triai-reader", "triai-daemon", "daemon-build.json", "reader-pin.json",
             "comparison.json", "initial.json"}
WIN_FILES = {"probe.json", "store/workspace", "store/policy.json", "store/catalog.lbug"}
OBJECT = re.compile(r"store/objects/[a-f0-9]{64}(?:-[a-f0-9]{64})?")
LIMIT = 1 << 30
MATERIAL = REPO / "triai-service-material"
DATA_FILE = f"service-input-{WINDOWS}.zip"


def locator(target):
    raw = os.environ.get("TRIAI_SERVICE_LOCATORS") or "{}"
    ids = json.loads(raw, object_pairs_hook=unique_object)
    require(isinstance(ids, dict) and set(ids) <= MAC | {WINDOWS}
            and all(isinstance(v, str) and re.fullmatch("[1-9][0-9]{0,15}", v)
                    and int(v) < 2**53 for v in ids.values())
            and len(set(ids.values())) == len(ids), "invalid service artifact locators")
    return ids.get(target, "")


def approval(target, info, key, located):
    pins = ("TRIAI_WINDOWS_PROBE_SHA256",) if target == WINDOWS else (
        "TRIAI_MAC_BUILD_SHA256", "TRIAI_MAC_PIN_SHA256", "TRIAI_MAC_COMPARISON_SHA256",
        "TRIAI_MAC_INITIAL_SHA256")
    require(all(re.fullmatch("[a-f0-9]{64}", os.environ.get(name, ""))
                and os.environ[name].strip("0") for name in pins),
            "missing independent platform approvals")
    if target in MAC:
        require(re.fullmatch("[A-Z0-9]{10}", os.environ.get("TRIAI_MAC_TEAM", ""))
                and os.environ.get("TRIAI_MAC_WORKSPACE") and os.environ.get("TRIAI_MAC_RELEASE"),
                "missing macOS pair identity")
    raw = os.environ.get("TRIAI_SERVICE_APPROVALS") or "{}"
    policies = json.loads(raw, object_pairs_hook=unique_object)
    require(isinstance(policies, dict) and set(policies) <= MAC | {WINDOWS},
            "unknown service input target")
    if target not in policies:
        require(not located and os.environ.get(key), "missing independent service approval")
        return None
    require(not os.environ.get(key), "ambiguous service approval")
    item = policies[target]
    expected = {name: info[name] for name in ("commit", "version")}
    expected.update(repository_id=int(os.environ["GITHUB_REPOSITORY_ID"]), target=target)
    if not located:
        require(target == WINDOWS and os.environ["GITHUB_EVENT_NAME"] in {"workflow_dispatch", "schedule"}
                and isinstance(item, dict) and isinstance(item.get("archive_commit"), str)
                and len(item["archive_commit"]) == len(info["commit"])
                and re.fullmatch("[0-9a-f]{40}(?:[0-9a-f]{24})?", item["archive_commit"])
                and item["archive_commit"].strip("0") and item["archive_commit"] != info["commit"],
                "expected an independently approved Windows data commit")
        expected.update(archive_commit=item["archive_commit"], redistributable=True, non_sensitive=True)
    require(isinstance(item, dict) and set(item) == set(expected) | {
        "size", "sha256", "issued_at", "expires_at"
    } and all(type(item[k]) is type(v) and item[k] == v for k, v in expected.items()),
            "unapproved repository, commit, version or target")
    require(all(type(item[k]) is int for k in ("size", "issued_at", "expires_at"))
            and 0 < item["issued_at"] <= time.time() < item["expires_at"]
            and 0 < item["size"] <= LIMIT
            and isinstance(item["sha256"], str) and re.fullmatch("[0-9a-f]{64}", item["sha256"])
            and item["sha256"].strip("0"), "invalid service artifact approval")
    return item


def stage_data(item, build):
    """Check the sparse checkout before any package dependency can run."""
    commit = item["archive_commit"]
    directory(MATERIAL, {".git", DATA_FILE})
    snapshot(MATERIAL / ".git", folder=True)
    source = MATERIAL / DATA_FILE
    before = snapshot(source)
    require(source.stat().st_nlink == 1 and before[2] == item["size"], "invalid data checkout")
    git = shutil.which("git.exe")
    require(git and Path(git).is_absolute() and MATERIAL not in Path(git).resolve().parents,
            "expected host Git")

    def read(*args):
        return subprocess.check_output(
            [git, "--no-optional-locks", "--no-replace-objects", "-c", "protocol.allow=never",
             "-c", "core.hooksPath=NUL", "-C", str(MATERIAL), *args],
            stdin=subprocess.DEVNULL, timeout=90,
            env=dict(os.environ, GIT_TERMINAL_PROMPT="0", GIT_LFS_SKIP_SMUDGE="1"),
        )

    require(read("rev-parse", "--verify", "HEAD").strip() == commit.encode(), "wrong data commit")
    blob = read("hash-object", "--no-filters", "--", DATA_FILE).strip()
    require(len(blob) == len(commit) and re.fullmatch(b"[0-9a-f]{40}(?:[0-9a-f]{24})?", blob)
            and read("ls-tree", "-z", commit, "--", DATA_FILE)
            == b"100644 blob " + blob + b"\t" + DATA_FILE.encode() + b"\0"
            and digest(source) == item["sha256"] and snapshot(source) == before,
            "data file differs from approved Git blob")
    # Move the entire temporary checkout out of the source tree. Never import
    # its .git directory or use its files as a source/build working directory.
    isolated = build / "service-checkout"
    require(not os.path.lexists(isolated), "stale data checkout")
    MATERIAL.rename(isolated)
    folder = build / "approved-service"
    folder.mkdir()
    (isolated / DATA_FILE).rename(folder / DATA_FILE)


def extract(folder, root, item, windows, info):
    # The pinned download action has no cross-run override. Bind the envelope
    # name to this attempt too, independently of the reusable content digest.
    name = DATA_FILE if "archive_commit" in item else (
        f"service-input-{info['run_id']}-{info['attempt']}-{item['target']}.zip")
    directory(folder, {name})
    path = folder / name
    before = snapshot(path)
    require(path.stat().st_nlink == 1 and before[2] == item["size"]
            and digest(path) == item["sha256"], "service input digest mismatch")
    allowed = WIN_FILES if windows else MAC_FILES
    seen = set()
    with zipfile.ZipFile(path) as archive:
        entries = archive.infolist()
        require(len(entries) <= 8192 and sum(f.file_size for f in entries) <= LIMIT,
                "oversized service input")
        for f in entries:
            name = f.filename
            require(f.orig_filename == name and name not in seen
                    and (name in allowed or (windows and OBJECT.fullmatch(name)))
                    and not f.is_dir() and not f.flag_bits & 1
                    and not f.external_attr & 0x410
                    and stat.S_IFMT(f.external_attr >> 16) in (0, stat.S_IFREG)
                    and f.compress_type in (zipfile.ZIP_STORED, zipfile.ZIP_DEFLATED),
                    "unexpected service archive entry")
            seen.add(name)
        require(allowed <= seen and (not windows or seen != allowed), "incomplete service archive")
        if windows:
            (root / "store").mkdir()
            (root / "store/objects").mkdir()
        for f in entries:
            dest = root / f.filename
            with archive.open(f) as source, dest.open("xb") as out:
                shutil.copyfileobj(source, out, length=1024 * 1024)
            require(snapshot(dest)[2] == f.file_size, "short service input")
            if not windows:
                dest.chmod(0o500 if f.filename in {"triai-reader", "triai-daemon"} else 0o600)
    require(snapshot(path) == before and digest(path) == item["sha256"],
            "service input changed during extraction")


def clean_source(root, commit):
    # Derive a fresh detached mirror from the already checked workflow commit.
    # Never let the untrusted ZIP supply git configuration, hooks or a checkout.
    env = dict(PATH="/usr/bin:/bin", LC_ALL="C", GIT_CONFIG_NOSYSTEM="1",
               GIT_CONFIG_GLOBAL="/dev/null", GIT_ALLOW_PROTOCOL="file")
    for args in (["clone", "--no-hardlinks", "--no-checkout", "--no-tags", str(REPO), "source"],
                 ["-C", "source", "checkout", "--detach", commit]):
        subprocess.run(["/usr/bin/git", "-c", "core.hooksPath=/dev/null", *args],
                       cwd=root, stdin=subprocess.DEVNULL, check=True, env=env, timeout=180)


def windows_private(root, *, contents):
    # Only the newly allocated tree. Apply the same protected, owner-only
    # descriptor as windows_policy/security.rs; the daemon rechecks it.
    from windows.verify_installed import Windows
    win = Windows()
    win.validate(root)
    shell = Path(win.environment["PATH"]) / "WindowsPowerShell/v1.0/powershell.exe"
    script = r"""
$ErrorActionPreference = 'Stop'
$sid = [Security.Principal.WindowsIdentity]::GetCurrent().User.Value
$sddl = "O:$($sid)D:P(A;;FA;;;$sid)"
function Protect-Entry($entry) {
    if ($entry.Attributes -band [IO.FileAttributes]::ReparsePoint) { throw 'Redirected entry' }
    if ($entry.PSIsContainer) { $acl = New-Object Security.AccessControl.DirectorySecurity }
    else { $acl = New-Object Security.AccessControl.FileSecurity }
    $acl.SetSecurityDescriptorSddlForm($sddl)
    $entry.SetAccessControl($acl)
}
if ($env:TRIAI_CONTENTS -eq '1') {
    Get-ChildItem -LiteralPath $env:TRIAI_PATH -Recurse -Force | ForEach-Object { Protect-Entry $_ }
} else { Protect-Entry (Get-Item -LiteralPath $env:TRIAI_PATH -Force) }
"""
    subprocess.run([shell, "-NoProfile", "-NonInteractive", "-Command", script],
                   env=dict(win.environment, TRIAI_PATH=str(root), TRIAI_CONTENTS=str(int(contents))),
                   stdin=subprocess.DEVNULL, timeout=180, check=True)


@contextmanager
def provision(target, info, key, item, build):
    if item is None:
        yield Path(os.environ[key])
        return
    windows = target == WINDOWS
    base = Path(os.environ["LOCALAPPDATA"] if windows else "/private/tmp")
    snapshot(base, folder=True)
    require(base.is_absolute() and base.resolve(strict=True) == base, "invalid private parent")
    with tempfile.TemporaryDirectory(dir=base, prefix="triai-service-") as name:
        root = Path(name)
        for other in (REPO, build):
            require(root != other and root not in other.parents and other not in root.parents,
                    "service input overlaps source or build")
        if windows:
            windows_private(root, contents=False)
        extract(build / "approved-service", root, item, windows, info)
        if windows:
            windows_private(root, contents=True)
        else:
            clean_source(root, info["commit"])
        require(time.time() < item["expires_at"], "expired service input")
        yield root


def main():
    parser = argparse.ArgumentParser(allow_abbrev=False)
    parser.add_argument("phase", choices=("plan", "preflight", "build"))
    phase = parser.parse_args().phase
    info = identity()
    target = os.environ["TARGET"]
    require((os.name == "nt" and target == WINDOWS) or (sys.platform == "darwin" and target in MAC),
            "wrong service input platform")
    key = "TRIAI_WINDOWS_PROBE_ROOT" if target == WINDOWS else "TRIAI_MAC_PAIR_ROOT"
    located = locator(target)
    item = approval(target, info, key, located)
    archive_commit = item.get("archive_commit", "") if item is not None else ""
    build = Path(os.environ["RUNNER_TEMP"]).resolve(strict=True)
    if phase == "plan":
        require(not os.path.lexists(build / "approved-service"), "stale service download")
        if located:
            print("artifact_id=" + located)
        elif archive_commit:
            require(not os.path.lexists(MATERIAL) and not os.path.lexists(build / "service-checkout"),
                    "service checkout path already in use")
            print("archive_commit=" + archive_commit)
        return
    require(os.environ.get("TRIAI_SERVICE_SELECTED_ID", "") == located
            and os.environ.get("TRIAI_SERVICE_SELECTED_COMMIT", "") == archive_commit,
            "service source differs from selected download")
    if archive_commit and phase == "preflight":
        stage_data(item, build)
    with provision(target, info, key, item, build) as root:
        os.environ[key] = str(root)
        if target == WINDOWS and phase == "preflight":
            from windows import service_pair
            _, _, record = service_pair.inputs(build, info)
            service_pair._store(root, record)
        subprocess.run([sys.executable, "-B", HERE / "internal_build.py", phase, build,
                        "--target", target, *(["--approved-mac-pair"] if target in MAC else [])],
                       stdin=subprocess.DEVNULL, check=True)
        if item is not None:
            require(time.time() < item["expires_at"], "expired service input")


if __name__ == "__main__":
    main()
