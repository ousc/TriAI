"""Offline candidate gate. Python 3.11+ or 3.10 with tomli."""
import argparse
import json
from pathlib import Path
import re
import subprocess
try:
    import tomllib
except ModuleNotFoundError:
    import tomli as tomllib


def require(condition, message):
    if not condition:
        raise ValueError(message)


def inspect(repo, tag, metadata, previous=None):
    def git(*args):
        result = subprocess.run(["git", "--no-replace-objects", "-C", str(repo), *args],
                                check=True, capture_output=True)
        return result.stdout.decode("utf-8").strip()

    require(re.fullmatch(r"v(?:0|[1-9][0-9]*)(?:\.(?:0|[1-9][0-9]*)){2}(?:-[0-9A-Za-z-]+(?:\.[0-9A-Za-z-]+)*)?", tag),
            "invalid release tag")
    version = tag[1:]
    require(git("rev-parse", "--is-shallow-repository") == "false", "full history required")
    ref = "refs/tags/" + tag
    oid = git("rev-parse", "--verify", ref)
    commit = git("rev-parse", "--verify", ref+"^{commit}")
    require(metadata.get("protected") is True and metadata.get("ref") == ref
            and metadata.get("oid") == oid, "unprotected, moved or unverified tag")
    state = dict(tag=tag, oid=oid, commit=commit, version=version)
    require(previous is None or previous == state, "candidate moved")
    main = git("rev-parse", "--verify", "refs/remotes/origin/main^{commit}")
    require(metadata.get("main") == main, "stale main")
    require(git("merge-base", commit, main) == commit, "outside main")
    published = metadata.get("published")
    require(isinstance(published, list) and all(isinstance(x, str) for x in published),
            "missing published inventory")
    require(version not in published and tag not in published, "occupied version")
    paths = set(git("ls-tree", "-r", "--name-only", commit).splitlines())
    source = lambda path: git("show", commit+":"+path)
    workspace = tomllib.loads(source("Cargo.toml"))["workspace"]
    require(workspace["package"]["version"] == version, "workspace version mismatch")
    members = {p for p in paths if re.fullmatch(r"(?:crates/[^/]+|xtask)/Cargo.toml", p)}
    require({"crates/cli/Cargo.toml","crates/core/Cargo.toml"} <= members, "missing package")
    for path in members:
        configured = tomllib.loads(source(path))["package"]["version"]
        require(configured == version or configured == {"workspace": True}, f"version mismatch: {path}")
    for path in ("apps/desktop/package.json", "apps/desktop/src-tauri/tauri.conf.json"):
        if path.endswith("package.json") or path in paths:
            require(json.loads(source(path)).get("version") == version, f"version mismatch: {path}")
    return state


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("repo", type=Path)
    parser.add_argument("tag")
    parser.add_argument("metadata", type=Path, help="fresh trusted ref, oid, protected, main, published")
    parser.add_argument("snapshot", type=Path)
    parser.add_argument("phase", choices=("freeze", "before-sign", "before-publish"))
    args = parser.parse_args()
    saved = None
    if args.phase != "freeze":
        saved = json.loads(args.snapshot.read_text(encoding="utf-8"))
        require(isinstance(saved, dict), "invalid frozen candidate")
    result = inspect(args.repo, args.tag, json.loads(args.metadata.read_text(encoding="utf-8")), saved)
    if args.phase == "freeze":
        with args.snapshot.open("x", encoding="utf-8") as stream:
            json.dump(result, stream, sort_keys=True)
    print(json.dumps(result, sort_keys=True))
