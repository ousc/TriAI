#!/usr/bin/env python3
"""Independent metamorphic checks for the public triai-alignment CLI.

python3 tools/alignment/metamorphic.py BINARY NEW_DIR [--clang clang++]
Requires a host C++17 compiler with Clang JSON AST support and git. Generates
only isolated synthetic fixtures. No fixture answers are supplied to build.
Exit 0 if every check passed, 1 for failures/unknowns, 2 for execution errors.
"""
import argparse
import contextlib
from collections import Counter
import hashlib
import itertools
import json
from pathlib import Path
import subprocess

from capture import capture
from incremental import git


def dump(path, value):
    path.write_text(json.dumps(value, ensure_ascii=False, indent=2, sort_keys=True) + "\n")


def digest(data):
    return hashlib.sha256(data).hexdigest()


def run(*cmd, **kw):
    return subprocess.check_output(cmd, timeout=90, stderr=subprocess.STDOUT, **kw)


DOC = "# 访问\n`Bucket` 的下标大于或等于长度时，运行时抛出异常。\n"
SCALAR = "# 访问\n`index` 大于或等于 `length` 时，运行时抛出异常。\n"
HEAD = """struct Bucket { int length; int capacity; };
"""
SIG = "int fetch(Bucket bucket, int index, bool hit, bool enabled)"
GUARD = "if (index >= bucket.length) { throw 7; }"
BODY = GUARD + "\n    return 0;"
HELPER = """bool exceeds(Bucket packet, int slot) {
    return slot >= packet.length;
}
"""
CTOR = """struct Record {
    Bucket value;
    Record(Bucket input) : value(input) {}
};
"""
FORWARD = """template<class... Args>
bool relay(Args&&... args) {
    return exceeds(static_cast<Args&&>(args)...);
}
"""
CACHE = """struct Cache {
    Bucket stored;
    Bucket create(Bucket incoming, bool hit) {
        if (hit) return stored;
        stored = incoming;
        return stored;
    }
};
"""


def variants():
    def source(body=BODY, extra="", signature=SIG):
        return HEAD + extra + signature + " {\n    " + body + "\n}\n"

    yield "reference", source(), "same"
    yield "rename", source().replace("fetch", "obtain").replace("bucket", "bin").replace("index", "cursor"), "same"
    yield "exchange", source(BODY.replace("index >= bucket.length", "bucket.length <= index")), "same"
    yield "invert", source(BODY.replace("index >= bucket.length", "!(index < bucket.length)")), "same"
    yield "early-return", source("if (index < bucket.length) return 0;\n    throw 7;"), "same"
    yield "wrapper", source("if (exceeds(bucket, index)) { throw 7; }\n    return 0;", HELPER), "same"
    # The second caller intentionally passes a different index. Its actual
    # parameters must never be combined with the first caller's path.
    other = """int peek(Bucket bucket, int index) {
    if (exceeds(bucket, index - 1)) { throw 7; }
    return 0;
}
"""
    yield "shared-helper", source("if (exceeds(bucket, index)) { throw 7; }\n    return 0;", HELPER + other), "same"
    yield "shared-marker", source(extra="""int readOther(Bucket bucket, int index) {
    if (index < 0) { throw 7; }
    return 0;
}
"""), "same"
    yield "parameter-pack", source("if (relay(bucket, index)) { throw 7; }\n    return 0;", HELPER + FORWARD), "same"
    for name, code in [("constructor", "Record item(bucket);"),
                       ("assignment", "Record item({0, 0}); item.value = bucket;")]:
        yield name, source(code + "\n    " + BODY.replace("bucket.length", "item.value.length"), CTOR), "same"
    setup = "Cache cache{bucket};\n    auto result = cache.create(bucket, hit);\n    "
    guarded = BODY.replace("bucket.length", "result.length")
    yield "factory", source(setup + guarded, CACHE), "same"
    yield "stale-hit", source(setup.replace("cache{bucket}", "cache{{bucket.capacity, 0}}") + guarded, CACHE), "stale"
    yield "unrelated", source("if (enabled) { bucket.capacity = 0; }\n    " + BODY), "same"
    yield "boundary", source(BODY.replace(">=", ">")), "strict"
    yield "direction", source(BODY.replace(">=", "<")), "flip"
    yield "field", source(BODY.replace("length", "capacity")), "wrong-field"
    yield "enabled-configuration", source("#if ACTIVE\n    " + BODY + "\n#else\n    return 0;\n#endif"), "same"
    yield "configuration", source("#if ACTIVE\n    " + BODY + "\n#else\n    return 0;\n#endif"), "inactive"
    yield "other-object", source("Bucket other{bucket.capacity, 0};\n    " +
                                 BODY.replace("bucket.length", "other.length")), "wrong-field"


def scalar_variants():
    # A second positive control does not require struct-field alias analysis.
    for name, src, kind in variants():
        if name in {"reference", "exchange", "invert", "early-return", "boundary", "direction"}:
            code = src.replace(HEAD, "using int32_t = int;\n")
            code = code.replace("Bucket bucket, int index", "int32_t length, int32_t index")
            code = code.replace("bucket.length", "length")
            yield name, code, kind
            if name == "reference":
                yield "function-rename", code.replace("fetch", "obtain"), kind


# These finite test points are independent of the production parser. Both
# cache paths, both sides of the boundary, and unequal projections occur.
DOMAIN = list(itertools.product(range(3), range(3), range(-1, 4), (0, 1), (0, 1)))


def prediction(kind, length, capacity, index, hit, enabled):
    return {"same": index >= length, "strict": index > length,
            "flip": index < length, "wrong-field": index >= capacity,
            "inactive": False, "stale": index >= (capacity if hit else length)}[kind]


def oracle(clang, root, source, kind, flag, scalar):
    fn = "obtain" if "obtain(" in source else "fetch"
    # Compile only controlled fixtures. No test probes are in the Git archive.
    probe = root / "probe.cpp"
    probe.write_text(source + """
extern "C" int putchar(int);
int main() {
    for(int n=0;n<3;++n) for(int c=0;c<3;++c) for(int i=-1;i<=3;++i)
        for(int h=0;h<2;++h) for(int e=0;e<2;++e) {
            try { FUNC({n,c},i,h,e); putchar('0'); }
            catch (int code) { if(code!=7) return 2; putchar('1'); }
        }
}
""".replace("FUNC", fn).replace("{n,c}", "n" if scalar else "{n,c}"))
    binary = root / "probe"
    run(clang, "-std=c++17", flag, probe, "-o", binary)
    observed = run(binary).decode()
    expected = "".join("1" if prediction(kind, *p) else "0" for p in DOMAIN)
    if observed != expected:
        raise ValueError("fixture or compiler disagrees with independent oracle")
    changes = [p for p, b in zip(DOMAIN, observed)
               if prediction("same", *p) != (b == "1")]
    if bool(changes) != (kind != "same"):
        raise ValueError("vacuous transformation")
    return {"bits": observed, "counterexamples": changes}


def walk(node):
    yield node
    for child in node.get("inner", []):
        yield from walk(child)


def call_hints(clang, path, flag, file):
    """Import direct call coordinates only; no hand-written target identities."""
    ast = json.loads(run(clang, "-std=c++17", flag, "-Xclang", "-ast-dump=json", "-fsyntax-only", path))
    defs = {x["id"]: x["loc"] for x in walk(ast)
            if x.get("kind") == "FunctionDecl" and "offset" in x.get("loc", {})}
    data = path.read_bytes()

    def interval(loc):
        a, b = loc["offset"], loc["offset"] + loc["tokLen"]
        return dict(start=a, end=b, line=1 + data[:a].count(b"\n"), text=data[a:b].decode())

    calls = {}
    for x in walk(ast):
        if x.get("kind") != "CallExpr":
            continue
        for node in walk(x["inner"][0]):
            dest = defs.get(node.get("referencedDecl", {}).get("id"))
            if dest is not None:
                site, target = interval(node["range"]["begin"]), interval(dest)
                key = digest(json.dumps([file, site, target], sort_keys=True).encode())
                calls[key] = [file, dict(site=site, definition=target, callee=file,
                                         confirmed=False, id="navigation:" + key)]
    return list(calls.values())


def produce(prod, clang, root, source, kind, scalar):
    flag = "-DACTIVE=" + ("0" if kind == "inactive" else "1")
    observed = oracle(clang, root, source, kind, flag, scalar)
    repo = root / "git"
    repo.mkdir()
    git(repo, "init", "-q")
    (repo / "access.cpp").write_text(source)
    (repo / "constraint.md").write_text(SCALAR if scalar else DOC)
    git(repo, "add", "-A")
    tree = git(repo, "write-tree")
    commit = git(repo, "commit-tree", tree, "-m", "probe")
    git(repo, "update-ref", "refs/heads/main", commit)
    dump(root / "manifest.json", [dict(repo="fixture", git=str(repo / ".git"), tree=tree,
         commit=commit, scope=[], config=flag, documents=True, extensions=[".cpp"])])
    with (root / "capture.log").open("w") as log, contextlib.redirect_stdout(log):
        capture(root / "manifest.json", root / "input")
    file = dict(repo="fixture", commit=commit, config=flag, path="access.cpp")
    calls = call_hints(clang, repo / "access.cpp", flag, file)
    dump(root / "calls.json", calls)
    dump(root / "empty.json", [])
    (root / "build.log").write_bytes(run(prod, "build", root / "input", root / "empty.json",
                                           root / "calls.json", root / "cache", root / "full"))
    return file, observed, calls


def read(root, stem):
    return [json.loads(s) for s in (root / (stem + ".jsonl")).read_text().splitlines()]


def exact(span, data):
    lo, hi = span["start"], span["end"]
    return 0 <= lo < hi <= len(data) and data[lo:hi] == span["text"].encode()


def evaluate(root, source, file, calls, kind, scalar):
    full = root / "full"
    receipt = json.loads((full / "receipt.json").read_bytes())
    if receipt["summary"]["model_requests"] or receipt["calls"] != digest((root / "calls.json").read_bytes()):
        raise ValueError("model activity or different call input")
    ds = {r["id"]: r for r in read(full, "duties")}
    ps = {r["id"]: r for r in read(full, "points")}
    slices = {r["point"]: r["slice"] for r in read(full, "slices")}
    rows = []
    errors = []
    confirmed, differences = [], []
    func = "obtain" if "obtain(" in source else "fetch"
    for edge in read(full, "pairs"):
        if edge["point"] is None:
            continue
        d, p = ds[edge["duty"]], ps[edge["point"]]
        datum, point, pair = d["duty"], p["point"], edge["pair"]
        sl = slices.get(p["id"], {})
        spans = [point[k] for k in ("guard", "decl", "effect")]
        bound = (p["file"] == file and d["file"] == dict(file, path="constraint.md")
                 and exact(datum["span"], (SCALAR if scalar else DOC).encode()) and all(exact(s, source.encode()) for s in spans))
        entry = (func + "(") in point["decl"]["text"]
        target = (datum["subject"] == ("index" if scalar else "Bucket") and datum["op"] == ">="
                  and datum["outcome"] == "throw" and datum["stage"] == "runtime")
        required = {r["kind"]: i for i, r in enumerate(datum["roles"])}
        roles = {}
        for a, b in pair["mapping"]:
            if a < len(datum["roles"]) and b < len(point["operands"]):
                roles[datum["roles"][a]["kind"]] = point["operands"][b]["span"]["text"]
        row = dict(point=p["id"], duty=d["id"], status=pair["status"], target=target,
                   bound=bound, entry=entry, gaps=pair["gaps"], counter=pair["counter"],
                   reasons=pair["reasons"], roles=roles, unknown=sl.get("unknown", []),
                   spans=spans, calls=sl.get("calls", []))
        rows.append(row)
        positive = pair["status"] in ("local_support", "confirmed", "verified")
        if positive:
            if not bound or not target or not entry or point["outcome"] != "throw":
                errors.append(["foreign or missing evidence", p["id"]])
            elif kind != "same":
                errors.append(["false support for changed predicate", p["id"]])
            elif point["guard"]["text"] == "index < 0":
                errors.append(["shared diagnostic is not a shared cause", p["id"]])
            elif (not {"index", "limit"} <= required.keys() or not {"index", "limit"} <= roles.keys()
                  or not sl.get("sources") or pair["gaps"] or sl["unknown"]):
                errors.append(["unsupported operand identity", p["id"]])
            elif roles["index"] not in ("index", "cursor", "slot") or not (roles["limit"] == "length" if scalar else roles["limit"].endswith(".length")):
                errors.append(["role crossover", p["id"]])
            elif calls and not any(c.get("confirmed") for c in row["calls"]):
                errors.append(["no closed evidence for wrapper", p["id"]])
            else:
                confirmed.append(p["id"])
        if (kind != "same" and bound and entry and target and pair["status"] == "rejected"
                and pair["counter"] and point["outcome"] == "throw"):
            differences.append(p["id"])
    return dict(status="fail" if errors else "pass" if confirmed or differences else "unknown",
                receipt=receipt, rows=rows, errors=errors, confirmed=confirmed, differences=differences)


def witness(file, data):
    size = len(data.encode())
    sha = digest(data.encode())
    return dict(file=file, start=0, end=size, object=sha, digest=sha, text=data)


def local_claims(prod, root):
    # Direct verify is a separate, narrower contract. Avoid conflating a
    # verified local field comparison with an end-to-end constraint.
    same = "bool same(const Key& other) const { return first == other.first && second == other.second; }"
    files = {
        "base": same,
        "rename": same.replace("same", "matches").replace("other", "rhs"),
        "order": same.replace("first == other.first && second == other.second",
                              "second == other.second && first == other.first"),
        "negation": same.replace("second == other.second", "!(second == other.second)"),
        "field": same.replace("other.second", "other.first"),
        "object": same.replace("const Key& other", "const Key& other, const Key& third")
                      .replace("second == other.second", "third.second == other.second"),
        "config": same,
    }
    repo = root / "claim-git"
    repo.mkdir()
    git(repo, "init", "-q")
    for name, source in files.items():
        (repo / (name + ".hpp")).write_text(source)
    git(repo, "add", "-A")
    commit = git(repo, "commit-tree", git(repo, "write-tree"), "-m", "witnesses")
    git(repo, "update-ref", "refs/heads/main", commit)
    claims = {}
    for name, source in files.items():
        file = dict(repo="local", path=name + ".hpp", commit=commit, config="-DSIDE=1")
        req = dict(claim="member_equality_return", witness=witness(file, source))
        if name == "config":
            req["context"] = witness(dict(file, config="-DSIDE=0"), source)
        claims[name] = req
    path = root / "claims.json"
    dump(path, list(claims.values()))
    results = json.loads(run(prod, "verify", path))
    if len(results) != len(claims):
        raise ValueError("missing verify result")
    rows = {}
    for name, actual in zip(claims, results):
        expected = name in ("base", "order", "rename")
        original = claims[name]["witness"]
        if actual["status"] == "confirmed":
            status = "pass" if expected and all(actual[k] == original[k] for k in
                                                ("object", "digest", "start", "end")) else "fail"
        elif actual["status"] == "rejected":
            status = "fail" if expected else "pass"
        else:
            status = "error" if actual["status"] == "error" else "unknown"
        rows[name] = dict(expected=expected, status=status, result=actual)
    return rows


def main():
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("binary", type=Path)
    ap.add_argument("out", type=Path)
    ap.add_argument("--clang", default="clang++")
    args = ap.parse_args()
    prod, out = args.binary.resolve(), args.out.resolve()
    out.mkdir(parents=True)
    report = dict(binary=digest(prod.read_bytes()), script=digest(Path(__file__).read_bytes()),
                  compiler=run(args.clang, "--version").decode(), domain=DOMAIN, cases={})
    report["scalar"] = {}
    for group, fixtures in [("cases", variants()), ("scalar", scalar_variants())]:
        for name, source, kind in fixtures:
            root = out / (group + "-" + name)
            root.mkdir()
            try:
                file, observation, calls = produce(prod, args.clang, root, source, kind, group == "scalar")
                result = evaluate(root, source, file, calls, kind, group == "scalar")
                result.update(source=file, kind=kind, oracle=observation, hints=len(calls))
            except Exception as exc:
                result = dict(status="error", reason=str(exc))
                if isinstance(exc, subprocess.CalledProcessError):
                    (root / "error.log").write_bytes(exc.output or b"")
            report[group][name] = result
            print(group, name, result["status"], result.get("reason", ""), flush=True)
            dump(out / "report.json", report)
    report["local"] = local_claims(prod, out)
    # A preserved relation requires both sides. Any independently confirmed
    # variant stays in the record even when its baseline was unresolved.
    for group in ["cases", "scalar"]:
        baseline = report[group]["reference"]["status"]
        for case in report[group].values():
            if case["status"] == "pass" and case["kind"] == "same" and baseline != "pass":
                case.update(status="unknown", reason="baseline unconfirmed")
    for group in ["cases", "scalar", "local"]:
        counts = Counter(v["status"] for v in report[group].values())
        report[group + "_counts"] = dict(counts)
        print(group, dict(counts))
    dump(out / "report.json", report)
    states = set(report["cases_counts"]) | set(report["scalar_counts"]) | set(report["local_counts"])
    return 2 if "error" in states else 0 if states == {"pass"} else 1


if __name__ == "__main__":
    raise SystemExit(main())
