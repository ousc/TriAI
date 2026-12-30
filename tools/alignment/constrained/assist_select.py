"""Freeze one *retrieval-only* experiment, independent of the fact verifier.
Usage: python3 assist_select.py INPUT RUN > task.json . No reference labels.
"""
import hashlib
import json
import re
import sys
from pathlib import Path

inputs, run = map(Path, sys.argv[1:])
receipt = json.loads((run / "receipt.json").read_bytes())
plan = json.loads((run / "proposals.json").read_bytes())
if (receipt["summary"]["model_requests"] or plan["requests"]
        or plan["release"] != receipt["release"] or plan["eligible"]):
    raise ValueError("Expected a completed zero-call run without admissible fact jobs")
def index(name, key):
    with (run / (name + ".jsonl")).open("rb") as src:
        return {x[key]: x for x in map(json.loads, src)}

def canonical(x):
    return json.dumps(x, ensure_ascii=False, sort_keys=True, separators=(",", ":"))

def sha(b):
    return hashlib.sha256(b).hexdigest()

duties = index("duties", "id")
neg, rows = {}, []
with (run / "pairs.jsonl").open("rb") as src:
    for row in map(json.loads, src):
        pair, idx = row["pair"], row["duty"]
        if pair["counter"] and pair["status"] == "rejected":
            neg.setdefault(idx, row)
        elif (pair["status"] == "candidate" and "stage_match" in pair["reasons"]
              and {"operand_role_unknown", "ambiguous_operand_mapping"}.intersection(pair["gaps"])
              and "missing_operands" not in pair["gaps"]):
            rows.append(row)
rows = [x for x in rows if x["duty"] in neg]
wanted = {x["point"] for x in rows + list(neg.values())}
points = {}
with (run / "points.jsonl").open("rb") as src:
    for i, line in enumerate(src):
        if i in wanted:
            points[i] = json.loads(line)
            if points[i]["id"] != i:
                raise ValueError("Unexpected point numbering")
            if len(points) == len(wanted):
                break
slices = index("slices", "point")
groups = {canonical(g["mechanism"]): g for g in plan["groups"] if g["route"] == "collect_evidence"}

def mechanism(d, p, s, pair):
    gaps = {v.split(":")[0] for v in pair["gaps"] + d["unknown"] + p["unknown"] + s["unknown"]}
    if any(not c["confirmed"] for c in s["calls"]):
        gaps.add("open_call")
    used = {i for i, j in pair["mapping"]}
    return dict(action=d["action"], stage=d["stage"], predicate=p["op"], result=p["outcome"],
                missing=sorted({r["kind"] for i, r in enumerate(d["roles"]) if i not in used}),
                reasons=sorted(gaps))

def words(s):
    return {x.lower() for x in re.findall(r"[a-zA-Z_]\w{2,}|\d+", s, re.ASCII)}

def usable(role):
    return role["kind"] not in {"scope","conclusion","action","modality","stage","reference",
                                "outcome","operator","violation","unknown"} and 0 < len(role["span"]["text"]) <= 72

def choose(row):
    i, j = row["duty"], row["point"]
    d, p, s, pair = duties[i]["duty"], points[j]["point"], slices[j]["slice"], row["pair"]
    m = mechanism(d, p, s, pair)
    group = groups.get(canonical(m))
    if not group or not p["operands"] or not p["guard"]["text"] or not d["subject"]:
        return
    c = neg[i]
    n = points[c["point"]]["point"]
    roles = {k: r for k, r in enumerate(d["roles"]) if usable(r)}
    operands = {k: r for k, r in enumerate(p["operands"]) if usable(r)}
    if not roles or not operands or not n["guard"]["text"] or p["guard"]["text"] == n["guard"]["text"]:
        return
    def show(rs):
        return [[k, r["kind"], r["span"]["text"], r["unit"]] for k, r in rs.items()]
    shared = words(d["span"]["text"]) & words(p["guard"]["text"] + " " + p["decl"]["text"])
    if not shared:
        return
    source = next((r for r in s["sources"] if r["kind"].startswith(("definition:", "type:", "parameter:"))), None)
    data = dict(clause=d["span"]["text"], roles=show(roles), operands=show(operands),
                guard=p["guard"]["text"], on_true=p["truth"], effect=p["effect"]["text"],
                source=source and source["span"]["text"],
                counterexample=[n["guard"]["text"], c["pair"]["counter"]],
                unresolved=m["reasons"])
    if len(canonical(data).encode()) > 2400:
        return
    rank = (-len(shared), -len(pair["reasons"]), len(m["reasons"]), -group["obligations"], i, j)
    ids = dict(duty=duties[i], point=points[j], pair=row, slice=s,
               rejected_point=points[c["point"]], rejected_pair=c, group=group)
    return rank, data, ids

old = json.loads((Path(__file__).resolve().parent.parent / "task.json").read_bytes())
if old["release"] != receipt["release"]:
    raise ValueError("Release mismatch across rounds")

def focus(v):
    if not v:
        return False
    _, data, ids = v
    if ids["duty"]["key"] == old["evidence"]["duty"]["key"]:
        return False
    # Joint ambiguity: the subject occurs in an operand, yet provenance
    # of that operand is still open. Discard digit-only lexical overlaps.
    subject = ids["duty"]["duty"]["subject"].casefold()
    return subject.isalpha() and any(
        subject in words(text) for _, kind, text, _ in data["operands"]
        if kind != "constant"
    ) and "operand_source_unknown" in data["unresolved"]

valid = [v for v in map(choose, rows) if focus(v)]
if not valid:
    raise ValueError("No grounded retrieval probe")
rank, data, ids = min(valid, key=lambda t: t[0])

# Reopen the raw snapshot, including the negative example. Never trust an
# extracted span that is inconsistent with the input digest or byte range.
def check(file, spans):
    with (inputs / "catalog.jsonl").open("rb") as src:
        meta = next(r for r in map(json.loads, src) if r["file"] == file)
    with (inputs / "inputs.bin").open("rb") as src:
        src.seek(meta["offset"])
        body = src.read(meta["size"])
    if sha(body) != meta["hash"]:
        raise ValueError("File digest changed")
    if file == ids["point"]["file"]:
        p = ids["point"]["point"]
        lo = max(p["decl"]["start"], p["guard"]["start"] - 500)
        hi = min(p["effect"]["end"], p["guard"]["end"] + 320)
        while lo and (body[lo]&192)==128:
            lo -= 1
        while hi < len(body) and (body[hi]&192)==128:
            hi += 1
        data["context"] = {"start":lo,"end":hi,"text":body[lo:hi].decode()}
    for s in spans:
        if body[s["start"]:s["end"]] != s["text"].encode() or not s["text"]:
            raise ValueError("Invalid source span")

d = ids["duty"]["duty"]
check(ids["duty"]["file"], [d["span"]] + [r["span"] for r in d["roles"] if usable(r)])
for name in ["point", "rejected_point"]:
    p = ids[name]["point"]
    check(ids[name]["file"], [p["guard"], p["effect"], p["decl"]] +
          [r["span"] for r in p["operands"] if usable(r)])
if data["source"]:
    check(ids["point"]["file"], [r["span"] for r in ids["slice"]["sources"]
                                 if r["span"]["text"] == data["source"]])
print(canonical(dict(version="isolated-role-retrieval/2", release=receipt["release"],
                     rules=receipt["rules"], selection=rank, alternatives=len(valid),
                     evidence=ids, data=data, plan_version=plan["version"])))
