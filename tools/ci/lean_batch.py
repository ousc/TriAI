"""Translate core atom + unbound select pairs into a closed Lean program.

No subprocess privileges or answer-key inputs. The hosted job runs the generated
file separately and keeps its exact stdout before converting to exchange JSON.
"""
import argparse
from pathlib import Path
import re
import sys

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT/"tools/oracle"))
import exchange as ex


def core_inputs(directory, commit):
    for path in sorted(directory.glob("*.json")):
        batch = ex.loads(path.read_bytes())
        ex.validate(batch)
        ex.require(batch["commit"] == commit and batch["rules"] == "triai/1", "foreign input")
        if batch["scope"] == "core":
            yield path.name, batch


def render(batch):
    ex.validate(batch)
    ex.require(batch["scope"]=="core" and len(batch["cases"])==2, "expected core pair")
    ask, listing = batch["cases"]
    p=batch["package"]
    ex.require(ask["release"]==listing["release"]==p["release"], "release mismatch")
    ex.require(ask["op"]=="ask" and listing["op"]=="select", "operation mismatch")
    tag, name, *args = ask["input"]
    ex.require(tag=="atom" and isinstance(name,str) and re.fullmatch("R[0-9]{2}",name),
               "unknown relation")
    constructors=(ROOT/"lean/TriAI/Business.lean").read_text().split("def answerB",1)[0]
    arities={n:signature.count(": Nat") for n,signature in
             re.findall(r"^  \| (R[0-9]{2}) (.*)$",constructors,re.M)}
    ex.require(arities.get(name)==len(args) and all(map(ex.natural,args)), "unknown relation or arity")
    ex.require(listing["input"]==[name,[None]*len(args)], "unbound select required")
    rows=[]
    for table,values in p["rows"]:
        ex.require(re.fullmatch("[a-zA-Z][a-zA-Z0-9_]*",table),"unsafe table name")
        rows.append(f'("{table}",{values})')
    variables=[f"x{i}" for i in range(len(args))]
    atom=f".{name} {' '.join(map(str,args))}"
    select=f".{name} {' '.join(variables)}"
    return f'''private def run{ex.digest(batch)} : IO Unit := do
  let db : Base := ⟨{p["ids"]},[{','.join(rows)}]⟩
  collectOracle "{ex.digest(batch)}" db ({atom}) {len(args)} (fun xs =>
    match xs with
    | [{','.join(variables)}] => answerB db ({select})
    | _ => false)
'''


def program(batches):
    prefix=(ROOT/"lean/Oracle.lean").read_text()
    names=[ex.digest(b) for _,b in batches]
    ex.require(names and len(names)==len(set(names)), "empty or repeated inputs")
    return (prefix+"\n"+"\n".join(render(b) for _,b in batches)+
            "\ndef main : IO Unit := do\n"+"".join(f"  run{key}\n" for key in names))


def decode(batch, line):
    key, value = line.split(" ",1)
    ex.require(key==ex.digest(batch),"wrong Lean batch")
    if value=="INVALID_BASE":
        pairs=[("error",value)]*2
    else:
        member,rows=value.split(" ",1)
        pairs=[("member",ex.loads(member)),("rows",ex.loads(rows))]
    answers=[dict(id=c["id"],release=c["release"],kind=kind,value=item)
             for c,(kind,item) in zip(batch["cases"],pairs)]
    report=dict(batch_sha256=key,backend="lean-core",
                version=(ROOT/"lean/lean-toolchain").read_text().strip(),answers=answers)
    ex.require(len(ex.index(batch,report))==2,"incomplete Lean output")
    return report


if __name__=="__main__":
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument("directory",type=Path)
    parser.add_argument("commit")
    parser.add_argument("output",type=Path)
    parser.add_argument("--stdout",type=Path)
    args=parser.parse_args()
    inputs=list(core_inputs(args.directory,args.commit))
    if args.stdout is None:
        with args.output.open("x") as output:
            output.write(program(inputs))
    else:
        lines=args.stdout.read_text().splitlines()
        ex.require(inputs and len(lines)==len(inputs),"incomplete Lean execution")
        args.output.mkdir()
        for (name,batch),line in zip(inputs,lines):
            (args.output/name).write_bytes(ex.encode(decode(batch,line)))
