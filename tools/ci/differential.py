"""Bind each independently generated report tree to one checkout and run."""
import argparse
import hashlib
from pathlib import Path
import re
import sys

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT/"tools/oracle"))
import exchange as ex
import golden

ENGINES = ("lean", "rust", "native")


def sha(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def binding(commit, run, batches):
    ex.require(re.fullmatch("[0-9a-f]{40}([0-9a-f]{24})?",commit) and commit.strip("0"), "bad commit")
    ex.require(re.fullmatch("[0-9]+-[0-9]+",run), "bad run id/attempt")
    return dict(commit=commit, run=run, plan=sha(ROOT/"tools/rules/plan.json"),
                rules=sha(ROOT/"lean/model/index.json"),
                inputs=ex.digest({k:ex.digest(b) for k,(b,_) in batches.items()}),
                rust=sha(ROOT/"rust-toolchain.toml"), lock=sha(ROOT/"Cargo.lock"),
                lean=(ROOT/"lean/lean-toolchain").read_text().strip())


def create_inputs(directory, commit, run):
    batches=golden.fixture_set(commit)
    directory.mkdir(parents=True)
    inputs=directory/"inputs"
    inputs.mkdir()
    for name,(batch,_) in batches.items():
        golden.save(inputs/(name+".json"),batch)
    golden.save(directory/"input.json",binding(commit,run,batches))


def manifest(directory, engine, commit, run, batches):
    current=binding(commit,run,batches)
    ex.require(golden.load(directory/"input.json")==current,"wrong input stamp")
    if engine in ("rust","native"):
        pinned=re.search(r'^channel\s*=\s*"([^"]+)"',(ROOT/"rust-toolchain.toml").read_text(),re.M)[1]
        ex.require(("release: "+pinned) in (directory/"rustc.version").read_text().splitlines(),
                   "wrong Rust toolchain")
    inputs=directory/"inputs"
    golden.require_files(inputs,batches)
    for name,(batch,_) in batches.items():
        ex.require((inputs/(name+".json")).read_bytes()==ex.encode(batch),"mutated batch "+name)
    result=directory/"result"
    if engine=="native":
        native=golden.load(result/"collection.json")
        ex.require(native["commit"]==commit and native["enumeration"] is True
                   and native["batches"]==174 and native["queries"]==348,"incomplete native run")
        worker_hash=(directory/"worker.sha256").read_text().strip()
        ex.require(re.fullmatch("[0-9a-f]{64}",worker_hash),"missing native digest")
        version="ladybug-0.24.1/"+worker_hash
        ex.require(native["backend"]==version,"unexpected native build")
        label="triai-store"
        reports=result/"reports"
    elif engine=="lean":
        version=current["lean"]
        label="lean-core"
        reports=result
        ex.require((directory/"lean.version").read_text().startswith("Lean (version "+
                   version.split(":v")[1]+","), "wrong Lean toolchain")
    else:
        ex.require(engine=="rust","unknown backend")
        version=re.search(r'^version\s*=\s*"([^"]+)"',(ROOT/"Cargo.toml").read_text(),re.M)[1]
        label="rust-full"
        reports=result
    cases={k:b for k,(b,_) in batches.items() if engine!="lean" or b["scope"]=="core"}
    golden.require_files(reports,cases)
    for key,batch in cases.items():
        record=golden.load(reports/(key+".json"))
        ex.require((record["backend"],record["version"])==(label,version),key+": foreign backend")
        ex.require(len(ex.index(batch,record))==len(batch["cases"]),key+": missing result")
    files={}
    for p in sorted(directory.rglob("*")):
        ex.require(not p.is_symlink(),"unexpected link")
        if p.is_file() and p != directory/"receipt.json":
            files[p.relative_to(directory).as_posix()]=sha(p)
    return dict(engine=engine,version=version,identity=current,files=files)


def compare(root,commit,run):
    batches=golden.fixture_set(commit)
    dirs={engine:root/f"tri-{run}-{engine}" for engine in ENGINES}
    for engine,path in dirs.items():
        receipt=golden.load(path/"receipt.json")
        ex.require(receipt==manifest(path,engine,commit,run,batches),"modified artifact "+engine)
    comparison=golden.compare_all(*(dirs[e]/"result" for e in ("native","rust","lean")))
    ex.require(comparison["rules_sha256"]==sha(ROOT/"tools/rules/plan.json"),"wrong native rule version")
    ex.require(comparison["commit"]==commit and comparison["differences"]==0,"wrong collection")
    comparison["run"]=run
    comparison["receipts"]={e:sha(path/"receipt.json") for e,path in dirs.items()}
    return comparison


if __name__=="__main__":
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument("action",choices=["inputs","seal","compare"])
    parser.add_argument("directory",type=Path)
    parser.add_argument("commit")
    parser.add_argument("run")
    parser.add_argument("--engine",choices=ENGINES)
    args=parser.parse_args()
    if args.action=="inputs":
        create_inputs(args.directory,args.commit,args.run)
    elif args.action=="seal":
        receipt=manifest(args.directory,args.engine,args.commit,args.run,golden.fixture_set(args.commit))
        golden.save(args.directory/"receipt.json",receipt)
    else:
        result=compare(args.directory,args.commit,args.run)
        golden.save(args.directory/"comparison.json",result)
        print(args.commit,args.run,len(result["relations"]),"relations, zero differences")
