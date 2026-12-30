"""Read existing commit-bound callPlan targets. No new lookup or dispatch.
Usage: python3 tools/alignment/calls.py PLAN DEV_HOST OUTPUT.json

These navigation records are untrusted hints. Recheck both coordinate spans
against Git; only compiler/S02 evidence may establish a confirmed binding.
"""
import hashlib
import json
import os
import re
import subprocess
import sys
from collections import Counter
from pathlib import Path


def sha(data):
    return hashlib.sha256(data).hexdigest()


def git(path, *args):
    return subprocess.check_output(["git", "--git-dir=" + str(path), *args],
                                   env=ENV)


ENV = dict(PATH=os.environ["PATH"], GIT_NO_LAZY_FETCH="1",
           GIT_CONFIG_NOSYSTEM="1", GIT_CONFIG_GLOBAL=os.devnull,
           GIT_ALLOW_PROTOCOL="", GIT_NO_REPLACE_OBJECTS="1")


def pin(path, commit, tree):
    if not re.fullmatch("[a-f0-9]{40}|[a-f0-9]{64}", commit):
        raise ValueError("invalid revision")
    for repo in sorted((path / "history").glob("*/history.git")):
        if commit.encode() not in git(repo, "show-ref", "--hash").splitlines():
            continue
        if git(repo, "rev-parse", commit + "^{tree}").strip().decode() != tree:
            raise ValueError("wrong tree")
        blobs = {}
        for row in git(repo, "ls-tree", "-rz", commit).split(b"\0"):
            if row.startswith((b"100644 blob ", b"100755 blob ")):
                key, name = row.split(b"\t", 1)
                blobs[name.decode(errors="surrogateescape")] = key.split()[2].decode()
        return repo, blobs
    raise ValueError("unavailable revision " + commit)


def anchor(lines, offsets, item):
    line, column = item["line"], item["column"]
    word = item.get("symbol") or item["name"]
    if not word or not 0 < line <= len(lines) or column < 1:
        raise ValueError()
    raw = lines[line-1].decode()
    # TypeScript uses 1-based UTF-16 columns; Rust views use UTF-8 bytes.
    prefix = raw.encode("utf-16-le")[:(column-1)*2].decode("utf-16-le")
    if not raw.startswith(word, len(prefix)):
        raise ValueError()
    start = offsets[line-1] + len(prefix.encode())
    return dict(start=start, end=start+len(word.encode()), line=line, text=word)


def selected(index, doc, stats):
    for path, oid, checksum, fixed in doc["entries"]:
        suffix = Path(path).suffix or Path(path).name
        if suffix.lower() == ".lock" or Path(path).name.startswith("."):
            suffix = Path(path).name
        version = doc["recovery"] if fixed else doc["version"]
        key = sha(json.dumps([version, suffix, oid], ensure_ascii=False,
                             separators=(",", ":")).encode())
        cache = index / "navigation-blobs" / (key + ".json")
        if not cache.is_file() or cache.is_symlink():
            stats["missing"] += 1
            continue
        raw = cache.read_bytes()
        if b'"target":' not in raw:
            continue
        if raw[:64] != checksum.encode() or sha(raw[65:]) != checksum:
            stats["damaged"] += 1
            continue
        record = json.loads(raw[65:])
        if record["key"] != key or record["oid"] != oid:
            stats["stale"] += 1
            continue
        pairs = [site for row in record.get("plan", {}).get("rows", [])
                 for site in row["calls"] if site.get("target")]
        if pairs:
            yield path, oid, record["hash"], pairs, key


def import_calls(host, doc, repo, tree, stats):
    commit = doc["commit"]
    archive, blobs = pin(host, commit, tree)
    stats["files"] = len(blobs)
    stats["indexed"] = len(doc["entries"])
    with subprocess.Popen(["git", "--git-dir=" + str(archive), "cat-file", "--batch"],
                          env=ENV, stdin=subprocess.PIPE, stdout=subprocess.PIPE) as git_batch:
        for path, oid, digest, pairs, key in selected(host/"indexes", doc, stats):
            if blobs.get(path) != oid:
                stats["stale"] += 1
                continue
            git_batch.stdin.write(oid.encode()+b"\n")
            git_batch.stdin.flush()
            blob_id, kind, size = git_batch.stdout.readline().split()
            if kind != b"blob" or blob_id != oid.encode():
                raise ValueError("missing Git object")
            data = git_batch.stdout.read(int(size))
            if git_batch.stdout.read(1) != b"\n" or sha(data) != digest:
                raise ValueError("stale navigation source")
            lines = data.split(b"\n")
            offsets = [0]
            for line in lines:
                offsets.append(offsets[-1]+len(line)+1)
            source = dict(path=path, repo=repo, commit=commit, config="")
            for call in pairs:
                try:
                    site = anchor(lines, offsets, call)
                    definition = anchor(lines, offsets, call["target"])
                except (KeyError, ValueError, TypeError):
                    stats["unlocated"] += 1
                    continue
                identity = sha(json.dumps([repo, commit, path, key, site, definition],
                                           separators=(",", ":")).encode())
                stats["candidate"] += 1
                yield [source, dict(id="navigation:"+identity, site=site, callee=source,
                                    definition=definition, confirmed=False)]
        git_batch.stdin.close()
        if git_batch.wait():
            raise ValueError("archive read failed")


def main(plan, host, output):
    mounts = json.loads(plan.read_text())["mounts"]
    docs = {}
    for file in sorted((host/"indexes").glob("*/navigation.json")):
        doc = json.loads(file.read_bytes())
        prior = docs.get(doc["commit"])
        if not prior or len(prior["entries"]) < len(doc["entries"]):
            docs[doc["commit"]] = doc
    temp = output.with_suffix(".partial")
    stats = {}
    with temp.open("w") as stream:
        stream.write("[")
        sep = ""
        for slot, (commit, tree) in sorted(mounts.items()):
            counts = stats[slot] = Counter()
            if commit not in docs:
                counts["missing_index"] += 1
                continue
            for edge in import_calls(host, docs[commit], slot, tree, counts):
                stream.write(sep + json.dumps(edge, separators=(",", ":"), ensure_ascii=False))
                sep = ",\n"
            print(slot, counts, flush=True)
        stream.write("]\n")
    temp.replace(output)
    output.with_suffix(".summary.json").write_text(json.dumps(stats, sort_keys=True))


if __name__ == "__main__":
    main(*map(Path, sys.argv[1:]))
