#!/usr/bin/env python3
"""VA1 metamorphic check. Never give the checker, references, or generated
expectations to the producer. Retain the transformed archive and its output.
The outer harness separately audits the full production process's read set.
"""
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys

sys.dont_write_bytecode=True
from seal import run as sealed_run

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[2]
OLD = b"sema_varray_size_match"
NEW = b"q_" + hashlib.sha256(b"relocated diagnostic").hexdigest()[:len(OLD)-2].encode()
FILE = "src/Sema/TypeCheckBuiltinExpr.cpp"
DEFS = "include/cangjie/Basic/DiagRefactor/DiagnosticSema.def"
MOVED = "src/Sema/Unit_a3c19.cpp"
SHIFT = 19
def sha(data):
    return hashlib.sha256(data).hexdigest()

def encode(value):
    return json.dumps(value, separators=(",", ":"), ensure_ascii=False).encode()

def require(ok, message):
    if not ok:
        raise ValueError(message)

def relocate(input_dir, dest):
    snap = json.loads((input_dir / "snapshot.json").read_bytes())
    require(sha((input_dir / "catalog.jsonl").read_bytes()) == snap["catalog"], "input catalog digest")
    dest.mkdir()
    edits = []
    with (input_dir/"inputs.bin").open("rb") as old, (dest/"inputs.bin").open("wb") as new, (dest/"catalog.jsonl").open("wb") as catalog:
        for row in map(json.loads, (input_dir/"catalog.jsonl").open("rb")):
            f = row["file"]
            if "offset" in row:
                old.seek(row["offset"])
                data = old.read(row["size"])
                require(sha(data) == row["hash"], "bad input object")
                row["offset"] = new.tell()
                if f["repo"] == "compiler":
                    path = f["path"]
                    require(path != MOVED and NEW not in data, "mutation name collision")
                    if path in (FILE, DEFS):
                        require(data.count(OLD) == 1, "diagnostic reference changed")
                        edit = {"path":path,"old_hash":row["hash"],"diagnostic":data.index(OLD)}
                        if path == FILE:
                            marker = b"bool TypeChecker::TypeCheckerImpl::ChkArrayLit("
                            require(data.count(marker) == 1, "ambiguous function")
                            begin = data.index(marker)
                            end = data.index(b"\n}",begin)
                            scope = data[begin:end]
                            require(scope.count(b"auto vt = DynamicCast<VArrayTy*>") == 1 and
                                    b"vt->size != static_cast<int64_t>(al.children.size())" in scope and
                                    not re.search(rb"\bqx\b", scope), "local does not bind uniquely")
                            edit["locals"] = [begin + m.start() for m in re.finditer(rb"\bvt\b", scope)]
                            data = b"\n"*SHIFT + data[:begin] + re.sub(rb"\bvt\b", b"qx", scope) + data[end:]
                            f["path"] = MOVED
                        data = data.replace(OLD,NEW)
                        row["hash"] = sha(data)
                        row["size"] = len(data)
                        row["oid"] = hashlib.sha1(b"blob %d\0"%len(data)+data).hexdigest()
                        edit.update(new_hash=row["hash"],destination=f["path"])
                        edits.append(edit)
                    else:
                        require(OLD not in data and FILE.encode() not in data, "additional compiler reference")
                new.write(data)
            catalog.write(encode(row)+b"\n")
    require(len(edits)==2,"expected definition and use")
    # Keep the parent pins for navigation, never claim synthetic blobs are
    # original Git objects. The catalog and snapshot identify this derived run.
    snap["derived_from"] = snap["catalog"]
    snap["catalog"] = sha((dest/"catalog.jsonl").read_bytes())
    (dest/"snapshot.json").write_bytes(encode(snap))
    return edits

def calls(source, output):
    count=0
    with source.open("rb") as src, output.open("wb") as dst:
        for raw in src:
            if FILE.encode() in raw:
                prefix = b"[" if raw.startswith(b"[[") else b""
                suffix = b"," if raw.rstrip().endswith(b",") else b"]"
                caller,edge = json.loads(raw.strip()[len(prefix):-1])
                for origin,area in ((caller,edge["site"]),(edge["callee"],edge["definition"])):
                    if origin["repo"]=="compiler" and origin["path"]==FILE:
                        origin["path"]=MOVED
                        for key in ("line","start","end"):
                            area[key]+=SHIFT
                        count+=1
                edge["id"]="navigation:"+sha(encode([caller,edge]))
                raw=prefix+encode([caller,edge])+suffix+b"\n"
            dst.write(raw)
    require(count>0,"no navigation sites relocated")
    return count

def compile_checker(work):
    deps=Path(os.getenv("CARGO_TARGET_DIR",ROOT/"target"))/"release/deps"
    cmd=["rustc","--edition=2021",str(HERE/"i.rs"),"-O","-Ldependency="+str(deps)]
    for name in ("serde_json","sha2"):
        lib=max(deps.glob("lib"+name+"-*.rlib"),key=lambda f:f.stat().st_mtime_ns)
        cmd+=["--extern",name+"="+str(lib)]
    cmd+=["-o",str(work/"inspect")]
    subprocess.run(cmd,check=True)
    return cmd

def main(source,run,binary,out):
    work=out.with_suffix(".work")
    if "--check-only" not in sys.argv[5:]:
        work.mkdir(parents=True)
        edits=relocate(source,work/"input")
        moved=calls(source.parent/"calls.json",work/"calls.json")
        prod=work/"producer"
        shutil.copy2(binary,prod)
        build=[str(prod),"build",str(work/"input"),str(source.parent/"baseline/observations.json"),
               str(work/"calls.json"),str(source.parent/"va/cache"),str(work/"result")]
        (work/"experiment.json").write_bytes(encode(dict(command=build,binary=sha(prod.read_bytes()),edits=edits,
            relocated_endpoints=moved,identifier=NEW.decode(),shift=SHIFT)))
        Path(build[5]).mkdir(parents=True, exist_ok=True)
        sealed_run(prod,build[2:5],build[5:7],build[1:],work/"production")
    compile_checker(work)
    subprocess.run([work/"inspect",source,run,binary,out],check=True)

if __name__=="__main__":
    args=list(map(lambda p:Path(p).resolve(),sys.argv[1:5]))
    if len(args)!=4:
        sys.exit("isolate.py INPUT_DIR RUN_DIR PROD_BINARY OUT_JSON [--check-only]")
    try:
        main(*args)
    except Exception as e:
        if not args[-1].exists():
            args[-1].write_bytes(encode({"isolation":{"status":"error","reason":str(e),"observed":{"input":str(args[0]),"run":str(args[1])}}}))
        raise
