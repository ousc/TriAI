#!/usr/bin/env python3
"""Regression protocol for the Rust S14 command, using isolated Git snapshots.

Run python3 tools/alignment/incremental.py /path/to/triai-alignment NEW_DIRECTORY
The saved outputs can be inspected individually. Only source summaries are
expected to be reused. Higher layers are regenerated conservatively.
"""
import argparse
from collections import Counter
from contextlib import redirect_stdout
from itertools import chain
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import time

from capture import capture

SOURCES = {
    "rules.md": """# 数据包
禁止打开 `Parcel`。
`Parcel` 的声明长度必须与实际长度相等，否则编译报错。
以下操作适用于 `Parcel`：
- 如果下标大于或等于长度，则编译报错。
禁止读取 `CipherWord`。
""",
    "names.md": """**Parcel** means an opaque message throughout this specification.
**标识符** 是消息的标记。
""",
    "check.cpp": """struct Parcel { int length; };
void ReportDiagnostic(int);
enum Issue { SizeMismatch, OtherError };
bool checkParcel(Parcel declared, int actual, bool enabled) {
#if ACTIVE
    if (!enabled) return true;
    if (declared.length != actual) {
        ReportDiagnostic(SizeMismatch);
        return false;
    }
#endif
    return true;
}
""",
    "helper.cpp": """struct Pair { bool ok; int limit; };
Pair checkSize(int actual, int expected) {
    bool same = actual == expected;
    if (same) return {true, expected};
    return {false, actual};
}
bool readParcel(int actual, int expected) {
    auto answer = checkSize(actual, expected);
    if (!answer.ok) return false;
    return true;
}
""",
    "write.cpp": """struct Header { int length; };
bool writeParcel(Header& packet, int expected, int actual) {
    packet.length = expected;
    if (packet.length != actual) return false;
    return true;
}
""",
    "other.cpp": """bool isUpperBound(int index, int length) {
    if (index >= length) return false;
    return true;
}
""",
}


def candidate(name):
    return f"""bool {name}(int actual, int expected) {{
    if (expected != actual) return false;
    return true;
}}
"""


def variants():
    for name, file, old, new in [
        ("alias", "names.md", "**标识符**", "**标识符**（CipherWord）"),
        ("lead", "rules.md", "以下操作适用于 `Parcel`", "以下操作适用于 `Box`"),
        ("exception", "rules.md", "禁止打开", "除管理员外，禁止打开"),
        ("field-write", "write.cpp", "packet.length = expected", "packet.length = actual"),
        ("reverse", "check.cpp", "declared.length != actual", "declared.length == actual"),
        ("early-exit", "check.cpp", "!enabled", "enabled"),
        ("helper", "helper.cpp", "actual == expected", "actual != expected"),
        ("return-slot", "helper.cpp", "{false, actual}", "{false, expected}"),
        ("diagnostic", "check.cpp", "ReportDiagnostic(SizeMismatch)", "ReportDiagnostic(OtherError)"),
        ("move-diagnostic", "check.cpp", "ReportDiagnostic(SizeMismatch);", "\n        ReportDiagnostic(SizeMismatch);"),
        ("suppress", "check.cpp", "ReportDiagnostic(SizeMismatch);", "/* suppressed */"),
        ("compile-guard", "check.cpp", "#if ACTIVE", "#if NEW_FLAG"),
        ("swap", "other.cpp", "index >= length", "length <= index"),
        ("caller", "helper.cpp", "checkSize(actual, expected)", "checkSize(expected, actual)"),
    ]:
        assert SOURCES[file].count(old)==1
        yield name, {file:SOURCES[file].replace(old,new)}
    yield "candidate", {"added.cpp":candidate("readCipherWord")}
    yield "definition", {"conflict.md":"**Parcel** means a geographic region throughout this specification.\n"}
    yield "overload", {"other.cpp":SOURCES["other.cpp"]+candidate("isUpperBound").replace("int actual","long actual")}
    yield "withdraw", {"check.cpp":None}
    yield "top-k", {"many.cpp":"".join(candidate("checkParcelLength"+str(i)) for i in range(34))}
    yield "new-clause", {"extra.md":"`Header` 的长度必须与实际长度相等，否则编译报错。\n"}
    yield "configuration", {}
    yield "empty-index", {s:None for s in SOURCES if s.endswith(".cpp")}


def sha(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def save(path,value):
    path.write_text(json.dumps(value,ensure_ascii=False,indent=2,sort_keys=True)+"\n")


def git(root,*args):
    env=dict(PATH=os.environ["PATH"], GIT_CONFIG_GLOBAL=os.devnull, GIT_CONFIG_NOSYSTEM="1",
             GIT_AUTHOR_NAME="Fixture",GIT_AUTHOR_EMAIL="fixture@example.invalid",
             GIT_COMMITTER_NAME="Fixture",GIT_COMMITTER_EMAIL="fixture@example.invalid",
             GIT_AUTHOR_DATE="2020-01-01T00:00:00Z",GIT_COMMITTER_DATE="2020-01-01T00:00:00Z")
    return subprocess.check_output(["git","-c","core.hooksPath=/dev/null","-C",str(root),*args],env=env).decode().strip()


def snapshot(repo,root,name,changes,parent=None):
    root.mkdir()
    files={k:v for k,v in {**SOURCES,**changes}.items() if v is not None}
    # Each variant has exactly the base as parent. No probe sees another
    # variant's source tree or the result of any evaluation.
    for path in repo.iterdir():
        if path.name!=".git" and path.name not in files:
            path.unlink()
    for path,text in files.items():
        (repo/path).write_text(text)
    git(repo,"add","-A")
    tree=git(repo,"write-tree")
    if parent and not changes:
        commit=parent
    else:
        commit=git(repo,"commit-tree",tree,*(["-p",parent] if parent else []),"-m",name)
    git(repo,"update-ref","refs/heads/"+name,commit)
    pin=dict(repo="fixture",git=str(repo/".git"),tree=tree,commit=commit,scope=[],
             config="-DACTIVE="+("0" if name=="configuration" else "1"),
             documents=True,extensions=[".cpp"])
    save(root/"manifest.json",[pin])
    with (root/"capture.log").open("w") as stream, redirect_stdout(stream):
        capture(root/"manifest.json",root/"input")
    return commit


def build(binary,root,snapshot,cache,target):
    out=root/target
    start=time.monotonic()
    with (root/(target+".log")).open("w") as log:
        subprocess.run([binary,"build",snapshot,root.parent/"empty.json",root.parent/"empty.json",cache,out],
                       stdout=log,stderr=subprocess.STDOUT,check=True,timeout=120)
    elapsed=time.monotonic()-start
    data=json.loads((out/"receipt.json").read_bytes())
    if data["summary"]["model_requests"]!=0:
        raise RuntimeError("unexpected model use")
    files={f.name:sha(f) for f in out.iterdir() if f.suffix==".jsonl" or f.name in ("concepts.json","proposals.json")}
    required={"points.jsonl","pairs.jsonl","tasks.jsonl","slices.jsonl","duties.jsonl","concepts.json","proposals.json"}
    if not required<=files.keys():
        raise RuntimeError("incomplete inspection output")
    # query.rs stamps input mtimes and their digest in the header. Compare
    # format, base, postings, all embedded rows and offsets byte for byte.
    index=(out/"query.idx").read_bytes()
    if index[:8]!=b"TRIALN02" or len(index)<96:
        raise RuntimeError("unexpected query index format")
    files["query.idx (without freshness stamp)"]=hashlib.sha256(index[:8]+index[88:]).hexdigest()
    return dict(files=files,identity={k:data[k] for k in ("release","inputs","calls","rules","verifier","summary")},
                reused=data["reused"],elapsed=elapsed)


def rows(root,name):
    with (root/(name+".jsonl")).open() as f:
        return [json.loads(line) for line in f]


def evidence(root):
    # Exclude release IDs, revision addresses and file digests. A changed
    # commit alone cannot count as an observed semantic response.
    points=[r["point"] for r in rows(root,"points")]
    duties=[r["duty"] for r in rows(root,"duties")]
    concepts=json.loads((root/"concepts.json").read_bytes())
    tasks=rows(root,"tasks")
    return dict(points=points,duties=duties,
                paths=[r["file"]["path"] for r in rows(root,"points")],
                uses=[(x["text"],x["status"]) for x in concepts["occurrences"]],
                aliases=[x["text"] for x in concepts["aliases"]],
                ambiguity=Counter(x["status"] for x in concepts["occurrences"]),
                controls=[p["controls"] for p in points],
                guards=[p["guard"]["text"] for p in points],
                effects=[p["effect"]["text"] for p in points],
                terms=[p["terms"] for p in points],
                exceptions=[d["exceptions"] for d in duties],
                slices=[x["slice"] for x in rows(root,"slices")],
                keys=[x.get("keys") for x in tasks],
                ranked=[x["retained"] for x in tasks],
                pairs=[x["pair"] for x in rows(root,"pairs")],
                configuration=[x["file"]["config"] for x in rows(root,"units")])


def read_deltas(base,current,old,new):
    def units(root):
        return {u["file"]["path"]:u["key"] for u in rows(root,"units")}
    def postings(view):
        return {k:(n,bytes(digest).hex()) for keys in view["keys"] if keys for k,n,digest in keys}
    def diff(left,right):
        return {k:[left.get(k),right.get(k)] for k in sorted(left.keys()|right.keys())
                if left.get(k)!=right.get(k)}
    return dict(source_keys=diff(units(base),units(current)),
                posting_reads=diff(postings(old),postings(new)),
                recomputed_tasks=len(new["keys"]))


def compare(a,b):
    mismatches=[k for k in sorted(a["files"].keys()|b["files"].keys()) if a["files"].get(k)!=b["files"].get(k)]
    if a["identity"]!=b["identity"]:
        mismatches.append("identity")
    return mismatches


def witness(name,old,new):
    """Specific readback checks ignore metadata and Git change alone."""
    def evidence_values(row,key):
        if key=="sources":
            return [r["span"]["text"] for sl in row["slices"] for r in sl["sources"] if r["kind"].startswith("definition:")]
        if key=="early":
            return [c["text"] for p in row["points"] if "ReportDiagnostic" in p["effect"]["text"] for c in p["controls"] if "enabled" in c["text"]]
        if key=="controls":
            return [c["text"] for c in chain.from_iterable(row[key])]
        if key=="positions":
            return [p["effect"]["line"] for p in row["points"] if "ReportDiagnostic" in p["effect"]["text"]]
        if key=="lead":
            return [d["subject"] for d in row["duties"] if "下标" in d["span"]["text"]]
        if key=="exceptions":
            return [s["text"] for d in row["duties"] for s in d["exceptions"]]
        if key=="overload":
            return sorted({p["decl"]["text"] for p in row["points"] if "isUpperBound(" in p["decl"]["text"]})
        if key=="retrieved":
            return [row["paths"][n] for n in chain.from_iterable(row["ranked"])]
        if key=="postings":
            return {k:count for keys in row["keys"] if keys for k,count,*_ in keys if k in ("cipher","word","cipherword")}
        return row[key]
    def has(key,left,right):
        return (left in evidence_values(old,key) and right in evidence_values(new,key)
                and (left!=right and right not in evidence_values(old,key)))
    tests={
        "alias": lambda: "CipherWord" in new["aliases"] and ("CipherWord","unbound") in old["uses"]
                          and ("CipherWord","scope_unresolved") in new["uses"],
        "definition":lambda: ("Parcel","bound") in old["uses"] and ("Parcel","ambiguous") in new["uses"],
        "lead":lambda: has("lead","Parcel","Box"),
        "exception":lambda: not evidence_values(old,"exceptions") and any("管理员" in t for t in evidence_values(new,"exceptions")),
        "field-write":lambda: has("sources","expected","actual"),
        "helper":lambda:has("sources","actual == expected","actual != expected"),
        "caller":lambda:has("sources","checkSize(actual, expected)","checkSize(expected, actual)"),
        "reverse":lambda:has("guards","declared.length != actual","declared.length == actual") and old["pairs"]!=new["pairs"],
        "swap":lambda:has("guards","index >= length","length <= index"),
        "early-exit":lambda:has("guards","!enabled","enabled") and evidence_values(old,"early")!=evidence_values(new,"early"),
        "diagnostic":lambda:has("effects","ReportDiagnostic(SizeMismatch)","ReportDiagnostic(OtherError)"),
        "return-slot":lambda:has("effects","return {false, actual}","return {false, expected}"),
        "suppress":lambda:bool(evidence_values(old,"positions")) and not evidence_values(new,"positions"),
        "move-diagnostic":lambda:has("positions",8,9),
        "compile-guard":lambda:has("controls","#if ACTIVE","#if NEW_FLAG"),
        "candidate":lambda:"added.cpp" in evidence_values(new,"retrieved")
                   and any(v==0 and evidence_values(new,"postings").get(k,0)>0 for k,v in evidence_values(old,"postings").items()),
        "withdraw":lambda:"check.cpp" in evidence_values(old,"retrieved") and "check.cpp" not in new["paths"],
        "overload":lambda:len(evidence_values(old,"overload"))==1 and len(evidence_values(new,"overload"))==2,
        "top-k":lambda:"many.cpp" in evidence_values(new,"retrieved") and max(map(len,new["ranked"]))==20,
        "new-clause":lambda:any("Header" in d["span"]["text"] for d in new["duties"]) and len(new["duties"])>len(old["duties"]),
        "configuration":lambda:set(old["configuration"])=={"-DACTIVE=1"} and set(new["configuration"])=={"-DACTIVE=0"},
        "empty-index":lambda:bool(old["pairs"]) and not new["points"] and not new["pairs"] and not any(new["ranked"]),
    }
    return tests[name]()


def exercise(binary,out):
    out.mkdir(parents=True)
    repo=out/"git"
    repo.mkdir()
    git(repo,"init","-q","--template=")
    (out/"empty.json").write_text("[]")
    base=out/"base"
    initial=snapshot(repo,base,"base",{})
    origin=build(binary,base,base/"input",base/"cache","original")
    before=evidence(base/"original")
    report=dict(binary=sha(binary),base=origin,cases={},
                scope="Point extraction cache only. Rebuild all retrieval, evidence and ranks. Empty external call graph. Static source fixtures.")
    for name,changes in variants():
        run=out/name
        commit=snapshot(repo,run,name,changes,initial)
        shutil.copytree(base/"cache",run/"cache")
        inc=build(binary,run,run/"input",run/"cache","incremental")
        clean=build(binary,run,run/"input",run/"fresh","full")
        restored=build(binary,run,base/"input",run/"cache","restore")
        after=evidence(run/"incremental")
        changes_seen=[k for k in before if before[k]!=after[k]]
        expected=len([s for s in SOURCES if s.endswith(".cpp") and s not in changes])
        if name=="configuration":
            expected=0
        flags=[]
        if clean["reused"] or expected!=inc["reused"]:
            flags.append("cache reuse")
        if origin["identity"]["release"]==inc["identity"]["release"]:
            flags.append("unchanged release")
        if not changes_seen:
            flags.append("no extracted change")
        if not witness(name,before,after):
            flags.append("semantic witness absent")
        errors=compare(inc,clean)
        back=compare(restored,origin)
        report["cases"][name]=dict(commit=commit,incremental=inc,clean=clean,back_reused=restored["reused"],
                  expected_reuse=expected,changes=changes_seen,errors=errors,rollback_errors=back,flags=flags,
                  reads=read_deltas(base/"original",run/"incremental",before,after))
        print(name,inc["reused"],changes_seen,errors,back,flags,flush=True)
        report["totals"]=dict(variants=len(report["cases"]),
             identical=sum(not x["errors"] for x in report["cases"].values()),
             restored=sum(not x["rollback_errors"] for x in report["cases"].values()),
             witnesses=sum(not x["flags"] for x in report["cases"].values()),
             reused=sum(x["incremental"]["reused"] for x in report["cases"].values()))
        save(out/"report.json",report)
    if sha(binary)!=report["binary"]:
        raise RuntimeError("binary changed during experiment")
    if any(v["flags"] or v["errors"] or v["rollback_errors"] for v in report["cases"].values()):
        raise RuntimeError("inspect case flags in report.json")


if __name__=="__main__":
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary",type=Path)
    parser.add_argument("out",type=Path)
    args=parser.parse_args()
    exercise(args.binary.resolve(),args.out.resolve())
