"""Check measurements from isolated hosts. Does not install software or simulate a run."""
import argparse
import os
from pathlib import Path, PureWindowsPath, PurePosixPath
import platform
import re
import shutil

from build_identity import load
from verify_artifacts import digest, verify

TARGETS = {
    ("Darwin", "arm64"): "aarch64-apple-darwin",
    ("Darwin", "x86_64"): "x86_64-apple-darwin",
    ("Linux", "x86_64"): "x86_64-unknown-linux-gnu",
    ("Windows", "amd64"): "x86_64-pc-windows-msvc",
}
TOOLS = ("rustc", "cargo", "node", "pnpm", "gcc", "clang", "cc", "cl", "triai", "triai-daemon")
ENV = ("DYLD_LIBRARY_PATH", "DYLD_FALLBACK_LIBRARY_PATH", "LD_LIBRARY_PATH",
       "LIBRARY_PATH", "LD_PRELOAD", "DYLD_INSERT_LIBRARIES", "CARGO_TARGET_DIR")
STEPS = ("install", "start", "index", "offline-query", "close-window", "mcp-query",
         "stop-service", "mcp-unavailable", "uninstall", "reinstall", "reopen")


def require(ok, label):
    if not ok:
        raise ValueError(label)


def probe(paths):
    """Run before installation and after reverting the snapshot, never reset a host here."""
    require(paths, "provide known installation paths")
    return dict(target=TARGETS.get((platform.system(), platform.machine().lower())),
                system=platform.platform(), tools=[x for x in TOOLS if shutil.which(x)],
                overrides=[x for x in ENV if os.environ.get(x)],
                leftovers=[str(x) for x in paths if x.exists() or x.is_symlink()],
                scanned=[str(x) for x in paths])


def baseline(host, target):
    for key in ("snapshot","minimum_system","runtime","network_control","workspace_sha256"):
        require(isinstance(host.get(key), str) and host[key].strip(), key)
    require(re.fullmatch("[0-9a-f]{64}",host["workspace_sha256"]), "workspace digest")
    require(host.get("isolated") is True and host.get("source_checkout") is False, "isolation")
    before = host["before"]
    require(before == host["after"] and before["target"] == target, "wrong host or reset")
    require(before["system"] == host["minimum_system"], "minimum OS not exercised")
    require(before["scanned"] and all(before[k] == [] for k in ("tools","overrides","leftovers")),
            "unclean host")
    if "windows" in target:
        require(host.get("webview_preinstalled") is False, "WebView2 already installed")


def check(rows, evidence):
    for row in rows:
        key = row["target"] + Path(row["name"]).suffix
        folder = evidence / key
        require(not folder.is_symlink(), "redirected evidence")
        record = load(folder / "receipt.json")
        require(record["installer"] == row and record["source"] == "measured", key)
        baseline(record["host"], row["target"])
        steps = record["steps"]
        require([s["name"] for s in steps] == list(STEPS), "missing or reordered step")
        release = record["release"]
        require(isinstance(release,str) and release.strip(), "empty release")
        path_type = PureWindowsPath if "windows" in row["target"] else PurePosixPath
        path = path_type(record["cli_path"])
        require(path.is_absolute() and ".." not in path.parts and re.search("[一-鿿]",record["workspace"]),
                "unstable CLI or untested Unicode path")
        for s in steps:
            name = s["name"]
            log = folder / (name + ".log")
            require(log.is_file() and not log.is_symlink() and log.stat().st_size
                    and digest(log) == s["log_sha256"], f"{name}: log")
            require(s["offline"] is True, f"{name}: online")
            if name == "mcp-unavailable":
                require(s["status"] == "UNAVAILABLE" and s.get("release") is None, "silent fallback")
                continue
            require(s["status"] == "ok", name)
            if name in ("offline-query","mcp-query","reopen"):
                require(s["release"] == release and s["version"] == row["version"]
                        and s["cli_path"] == str(path), f"{name}: stale version or path")
    return len(rows)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("inventory", type=Path)
    parser.add_argument("installers", type=Path)
    parser.add_argument("evidence", type=Path)
    parser.add_argument("commit")
    parser.add_argument("version")
    args = parser.parse_args()
    files = verify(args.inventory,args.installers,args.commit,args.version)
    print(check(files,args.evidence), "installer receipt sets checked")
