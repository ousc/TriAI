"""Prepare Linux process launch adapters and pin the full VA1 experiment."""
from pathlib import Path
import json
import hashlib
import shutil
import subprocess
import sys

sys.dont_write_bytecode=True
n=Path(sys.argv[1]).resolve()
data=Path(sys.argv[2]).resolve()
sys.path.insert(0,str(n/"checker"))
import isolate
import ast_archive

# Only the platform launcher is replaced in these private build copies.
# Keep all checks, source reference hashes, group definitions and scoring.
def once(text, old, new):
    if text.count(old)!=1:
        raise ValueError("unexpected VA1 process launcher")
    return text.replace(old,new)


def replace_region(text,start,end,replacement):
    i=text.index(start)
    j=text.index(end,i)
    return once(text,text[i:j],replacement)


adapter=n/"adapter"
adapter.mkdir()
launch=json.dumps(str(n/"launch.py"))
run='Command::new('+launch+')'
g=(n/"checker/g.rs").read_text()
g=replace_region(g,"        let mut policy = self.profile.clone();","        let mut log =",'        let policy = self.profile.clone();\n')
g=replace_region(g,'Command::new("/usr/bin/sandbox-exec")','            .args(args)',run+'\n            .arg("./prod")\n')
g=replace_region(g,"    let profile=format!","    let t = Test",'''    let profile=String::from("Linux Landlock + seccomp; see linux-commands.jsonl");
''')
replay=(n/"checker/replay.rs").read_text()
replay=replace_region(replay,"    let profile=format!","    let run =",'''    let profile=String::from("Linux Landlock + seccomp; read-only query; see linux-commands.jsonl");
''')
replay=replace_region(replay,'Command::new("/usr/bin/sandbox-exec")','                &args[3],',run+'\n            .args([\n')
deps=Path("target/release/deps").resolve()
for name,source in [("g",g),("replay",replay)]:
    file=adapter/(name+".rs")
    file.write_text(source)
    cmd=["rustc","--edition=2021","-C","opt-level=1",str(file),"-Ldependency="+str(deps)]
    for lib in ("serde_json","sha2"):
        path=max(deps.glob(f"lib{lib}-*.rlib"),key=lambda x:x.stat().st_mtime_ns)
        cmd.extend(["--extern",f"{lib}={path}"])
    subprocess.run([*cmd,"-o",str(n/name)],check=True)

work=n/"i.work"
work.mkdir()
edits=isolate.relocate(data/"input",work/"input")
ast_archive.attach(data/"input",work/"input",Path(sys.argv[3]) if sys.argv[3] else None,edits)
count=isolate.calls(data/"calls.json",work/"calls.json")
shutil.copy2(n/"prod",work/"producer")
args=[work/"producer","build",work/"input",data/"baseline/observations.json",work/"calls.json",work/"cache",work/"result"]
(work/"experiment.json").write_bytes(isolate.encode(dict(
    command=list(map(str,args)), binary=isolate.sha((work/"producer").read_bytes()),
    edits=edits, relocated_endpoints=count, identifier=isolate.NEW.decode(), shift=isolate.SHIFT)))

files=[*(n/k for k in ("prod","a","b","c","d","e","f","g","replay","i","report","landlock","launch.py","seal.c","ast_archive.py","prepare.py","varray_score.py")),
       data/"baseline/observations.json",data/"calls.json"]
for path in [data/"input",work,adapter,n/"checker"]:
    files.extend(sorted(f for f in path.rglob("*") if f.is_file()))
with (n/"before").open("a") as out:
    for f in files:
        with f.open("rb") as stream:
            print(hashlib.file_digest(stream,"sha256").hexdigest(),"",f,file=out)
