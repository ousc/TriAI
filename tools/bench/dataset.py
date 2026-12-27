"""Deterministic pre-resolved call-site files, patches and independent answers."""
from hashlib import sha256
from collections import defaultdict
import argparse
import json
from pathlib import Path

from report import MANIFEST, require, trace, trace_id

PATCHES = 10
BATCH = 100
SOURCE_ONLY = PATCHES + 1


def check_layout():
    # The Rust path workload consumes a fixed numbering scheme. Never silently
    # generate new trace labels for a graph that still uses the old dimensions.
    require(MANIFEST["files"] == 10000 and MANIFEST["queries"] == [
        {"name": "reverse_lookup", "width": 1}, {"name": "wide_fanout", "width": 1000},
        {"name": "deep_chain", "depth": 256}, {"name": "impact_batch", "width": 32}],
        "incompatible graph dimensions")
    patches = [(j["release"], j["first_file"], j["files"]) for j in trace()
               if j["kind"] == "publish"]
    require(patches == [(i + 1, i * BATCH, BATCH) for i in range(PATCHES)],
            "incompatible patch schedule")


def encode(value):
    return (json.dumps(value, sort_keys=True, separators=(",", ":")) + "\n").encode()


def source(index, edited):
    # Each file owns one direct call of each shape and one chain link.
    caller = index + (10000 if edited else 0)
    group = index // 256
    edges = [[caller, 20000 + index], [30000 + index // 1000, caller]]
    if index < 9984:
        edges.append([caller, 31000 + index // 32])
    if group < 39:
        start = 40000 + 257 * group + index % 256
        edges.append([start, start + 1])
    return [index, edges, f"fn f{index}() {{ call({caller}); }}"]


def request(job):
    i = job["file"]
    return {
        "reverse_lookup": [20000 + i, "incoming", "direct"],
        "wide_fanout": [30000 + i // 1000, "outgoing", "direct"],
        "deep_chain": [40000 + (i % 39) * 257, "outgoing", "reachable"],
        "impact_batch": [31000 + (i % 312), "incoming", "direct"],
    }[job["query"]]


def oracle(job):
    i = job["file"]
    kind = job["query"]
    release = job["release"]
    require(type(i) is int and 0 <= i < MANIFEST["files"], "invalid file")
    require(type(release) is int and 0 <= release <= SOURCE_ONLY, "invalid release")
    if kind == "deep_chain":
        first = 40001 + (i % 39) * 257
        return list(range(first, first + 256))
    if kind == "wide_fanout":
        first, width = (i // 1000) * 1000, 1000
    elif kind == "impact_batch":
        first, width = (i % 312) * 32, 32
    elif kind == "reverse_lookup":
        first, width = i, 1
    else:
        raise ValueError("unknown query shape")
    # Revision 11 changes only the source text of files 0..99.
    return [x + (10000 if x < BATCH * min(release, PATCHES) else 0)
            for x in range(first, first + width)]


def digest(root):
    h = sha256()
    for path in sorted(root.rglob("*")):
        if path.is_file() and path != root / "sha256":
            data = path.read_bytes()
            h.update(encode([path.relative_to(root).as_posix(), len(data)]))
            h.update(data)
    return h.hexdigest()


def build(root):
    check_layout()
    root.mkdir()
    files = root / "files"
    files.mkdir()
    (root / "manifest").write_bytes(encode([MANIFEST, trace_id()]))
    current = [source(i, False) for i in range(MANIFEST["files"])]
    for i, item in enumerate(current):
        (files / str(i)).write_bytes(encode(item))
    fingerprints = [sha256(encode(current).rstrip()).hexdigest()]
    with (root / "answers").open("wb") as output:
        for job in trace():
            if job["kind"] == "publish":
                start = job["first_file"]
                patch = [source(i, True) for i in range(start, start + job["files"])]
                (root / str(job["release"])).write_bytes(encode(patch))
                current[start:start + len(patch)] = patch
                fingerprints.append(sha256(encode(current).rstrip()).hexdigest())
            elif job["kind"] == "query":
                output.write(encode([job["id"], request(job), oracle(job)]))
    for item in current[:BATCH]:
        item[2] += " // source-only"
    (root / str(SOURCE_ONLY)).write_bytes(encode(current[:BATCH]))
    fingerprints.append(sha256(encode(current).rstrip()).hexdigest())
    (root / "fingerprints").write_bytes(encode(fingerprints))
    result = digest(root)
    (root / "sha256").write_text(result)
    return result


def replay_graph(files):
    """Read the emitted edges. This path never calls the arithmetic oracle."""
    forward, reverse = defaultdict(set), defaultdict(set)
    for _, edges, _ in files:
        for caller, callee in edges:
            forward[caller].add(callee)
            reverse[callee].add(caller)

    def lookup(params):
        key, direction, scope = params
        index = reverse if direction == "incoming" else forward
        if scope == "direct":
            return index[key]
        found = set()
        pending = list(index[key])
        while pending:
            node = pending.pop()
            if node not in found:
                found.add(node)
                pending.extend(index[node])
        return found
    return lookup


def verify(root):
    """Check all archived answers against the actual file and patch stream."""
    check_layout()
    fingerprint = digest(root)
    require((root / "sha256").read_text() == fingerprint, "dataset digest mismatch")
    require((root / "manifest").read_bytes() == encode([MANIFEST, trace_id()]), "wrong workload")
    count = MANIFEST["files"]
    require({p.name for p in (root / "files").iterdir()} == set(map(str, range(count))),
            "wrong file set")
    current = [json.loads((root / "files" / str(i)).read_bytes()) for i in range(count)]
    require(all(item[0] == i for i, item in enumerate(current)), "wrong file index")
    hashes = json.loads((root / "fingerprints").read_bytes())
    require(len(hashes) == len(set(hashes)) == SOURCE_ONLY + 1, "wrong revision count")
    pending = {j["id"]: j for j in trace() if j["kind"] == "query"}
    jobs = defaultdict(list)
    with (root / "answers").open("rb") as stream:
        for line in stream:
            key, params, answer = json.loads(line)
            job = pending.pop(key, None)
            require(job is not None, "unknown or duplicate query")
            require(request(job) == params, f"wrong request {key}")
            require(all(type(v) is int for v in answer), f"invalid member {key}")
            jobs[job["release"]].append((key, params, answer))
    require(not pending, "missing answers")
    checked = 0
    for revision, expected_hash in enumerate(hashes):
        if revision:
            rows = json.loads((root / str(revision)).read_bytes())
            start = 0 if revision == SOURCE_ONLY else BATCH * (revision - 1)
            require([row[0] for row in rows] == list(range(start, start + BATCH)), "wrong patch span")
            for index, edges, text in rows:
                _, previous, old_text = current[index]
                require((edges == previous) == (revision == SOURCE_ONLY), "wrong patch type")
                require(text != old_text, "unchanged patch source")
            current[start:start + BATCH] = rows
        require(sha256(encode(current).rstrip()).hexdigest() == expected_hash, "wrong snapshot hash")
        lookup = replay_graph(current)
        for key, params, answer in jobs[revision]:
            actual = lookup(params)
            require(len(actual) == len(answer) and actual == set(answer), f"wrong members {key}")
            checked += 1
        # Check the full boundary, even when the trace does not happen to
        # issue a query for the last file affected by a given revision.
        for i in range(count):
            caller = i + (10000 if i < min(revision, PATCHES) * BATCH else 0)
            require(lookup([20000+i, "incoming", "direct"]) == {caller}, "wrong caller")
    return dict(sha256=fingerprint, files=count, snapshots=len(hashes), answers=checked)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--verify", action="store_true", help="replay an existing dataset")
    parser.add_argument("directory", type=Path)
    args = parser.parse_args()
    print(json.dumps(verify(args.directory), sort_keys=True) if args.verify else build(args.directory))
