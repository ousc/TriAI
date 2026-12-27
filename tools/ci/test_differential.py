"""Offline transport mutation tests. Fabricated rows, never actual engine output."""
from pathlib import Path
from tempfile import TemporaryDirectory
import re
import unittest

from differential import ROOT, ENGINES, binding, create_inputs, compare, manifest, ex, golden
from lean_batch import decode, program, render

SHA="a"*40
RUN="120-2"


def mock(root,engine,batches):
    path=root/f"tri-{RUN}-{engine}"
    create_inputs(path,SHA,RUN)
    result=path/"result"
    result.mkdir()
    reports=result
    plan=binding(SHA,RUN,batches)["plan"]
    if engine!="lean":
        compiler=re.search(r'^channel\s*=\s*"([^"]+)"',(ROOT/"rust-toolchain.toml").read_text(),re.M)[1]
        (path/"rustc.version").write_text(f"release: {compiler}\n")
    if engine=="native":
        label,version="triai-store","ladybug-0.24.1/"+"b"*64
        (path/"worker.sha256").write_text("b"*64)
        golden.save(result/"collection.json",dict(commit=SHA,backend=version,enumeration=True,batches=174,queries=348))
        reports=result/"reports"
        for sub in ("audit","reports","inputs"):
            (result/sub).mkdir()
    elif engine=="lean":
        label,version="lean-core",(ROOT/"lean/lean-toolchain").read_text().strip()
        (path/"lean.version").write_text("Lean (version "+version.split(":v")[1]+", test)")
    else:
        label="rust-full"
        version=re.search(r'^version\s*=\s*"([^"]+)"',(ROOT/"Cargo.toml").read_text(),re.M)[1]
    for name,(batch,truth) in batches.items():
        if engine=="lean" and batch["scope"]!="core":
            continue
        file=name+".json"
        valid=type(truth) is bool
        if engine=="native":
            golden.save(result/"inputs"/file,batch)
            golden.save(result/"audit"/file,dict(imported=dict(rules_sha256=plan),scans=[
                dict(id=c["id"],route="Fact+Keyed/test" if valid else "validation",
                     package_sha256=batch["package_sha256"] if valid else None)
                for c in batch["cases"]]))
        answers=[]
        for c in batch["cases"]:
            kind,value=("member",truth) if valid else ("error",truth)
            if valid and c["op"]=="select":
                kind,value="rows",[batch["cases"][0]["input"][2:]] if truth else []
            answers.append(dict(id=c["id"],release=c["release"],kind=kind,value=value))
        golden.save(reports/file,dict(batch_sha256=ex.digest(batch),backend=label,version=version,answers=answers))
    golden.save(path/"receipt.json",manifest(path,engine,SHA,RUN,batches))
    return path


class Contracts(unittest.TestCase):
    def test_reference_generator_is_closed_and_rejects_unknown_atoms(self):
        core=[(k,b) for k,(b,_) in golden.fixture_set(SHA).items() if b["scope"]=="core"]
        self.assertEqual(len(core),170)
        self.assertEqual(program(core).count("private def run"),170)
        batch=core[0][1]
        output=decode(batch,ex.digest(batch)+" INVALID_BASE")
        self.assertEqual([a["kind"] for a in output["answers"]],["error","error"])
        with self.assertRaises(ValueError):
            decode(batch,"b"*64+" false []")
        batch["cases"][0]["input"][1]="R99"
        with self.assertRaisesRegex(ValueError,"unknown"):
            render(batch)

    def test_mixed_foreign_or_incomplete_outputs_cannot_pass(self):
        batches=golden.fixture_set(SHA)
        self.assertEqual(binding("b"*64,RUN,golden.fixture_set("b"*64))["commit"],"b"*64)
        with TemporaryDirectory() as tmp:
            root=Path(tmp)
            paths={e:mock(root,e,batches) for e in ENGINES}
            self.assertEqual(compare(root,SHA,RUN)["differences"],0)
            for engine,file in [("rust","input.json"),("lean","result/R01-positive.json"),
                               ("native","receipt.json"),("native","worker.sha256")]:
                target=paths[engine]/file
                raw=target.read_bytes()
                target.unlink()
                with self.assertRaises((ValueError,FileNotFoundError)):
                    compare(root,SHA,RUN)
                target.write_bytes(raw)
            receipt=paths["lean"]/"receipt.json"
            original=golden.load(receipt)
            for field,value in [("commit","f"*40),("run","120-1"),("plan","c"*64)]:
                changed=dict(original,identity=dict(original["identity"],**{field:value}))
                receipt.write_bytes(ex.encode(changed))
                with self.assertRaisesRegex(ValueError,"modified"):
                    compare(root,SHA,RUN)
            receipt.write_bytes(ex.encode(original))
            renamed=paths["rust"]/"result/R01-positive.json"
            invalid=golden.load(renamed)
            invalid["version"]="other"
            renamed.write_bytes(ex.encode(invalid))
            with self.assertRaisesRegex(ValueError,"foreign backend"):
                compare(root,SHA,RUN)


if __name__=="__main__":
    unittest.main()
