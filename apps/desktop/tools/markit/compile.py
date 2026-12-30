import portable
from pathlib import Path
import concurrent.futures as futures
import re, subprocess, graphlib, hashlib
from collections import defaultdict
files=defaultdict(list)
imports=defaultdict(set)
for lib in ['markit','seajson','codehl','mermaid4cj','mathtex']:
 for p in sorted(Path(lib,'src').rglob('*.cj')):
  if '_test_' in p.name or 'tests' in p.parts or p.name.endswith(('_test.cj','_bench.cj')):continue
  s=p.read_text()
  pkg=re.search(r'^package ([\w.]+)',s,re.M)
  if not pkg:continue
  name=pkg[1]
  files[name].append(str(p))
  imports[name].update(re.findall(r'^(?:public |internal |protected )?import ([\w.]+)',s,re.M))
graph=graphlib.TopologicalSorter()
seen=set()
dependencies={}
def visit(pkg):
 if pkg in seen:return
 seen.add(pkg)
 deps=set()
 for path in imports[pkg]:
  while path and path not in files:path=path.rpartition('.')[0]
  if path and path!=pkg:deps.add(path)
 dependencies[pkg]=sorted(deps)
 graph.add(pkg,*sorted(deps))
 for d in deps:visit(d)
visit('markit')
required={'mermaid4cj','mathtex','codehl.languages','codehl.themes'}
if not required.issubset(seen):
 raise RuntimeError(f"Missing renderer packages: {sorted(required-seen)}")
print(len(seen),'packages')
graph.prepare()
out=Path('out')
out.mkdir(exist_ok=True)
base=['cjc','--target=wasm32-js','--import-path','out','-Woff','unused']
compiler=subprocess.check_output(['cjc','--version'])
def build(pkg):
 lib=out/('lib'+pkg+'.a')
 # cjcj 0.0.8 LLVM fails instruction selection in RegexAdapter at -O2.
 flags=[] if pkg=='codehl.languages' else ['-O2']
 key=hashlib.sha256()
 key.update(str((base,flags,compiler,pkg)).encode())
 for name in files[pkg]:
  key.update(name.encode()+b'\0'+hashlib.sha256(Path(name).read_bytes()).digest())
 for dep in dependencies[pkg]: key.update((out/(dep+'.key')).read_bytes())
 marker=out/(pkg+'.key')
 if marker.exists() and lib.exists() and (out/(pkg+'.cjo')).exists() and marker.read_bytes()==key.digest(): return
 marker.unlink(missing_ok=True)
 r=subprocess.run(base+flags+['--output-type=staticlib',*files[pkg],'-o',str(lib)],stdout=subprocess.PIPE,stderr=subprocess.STDOUT)
 if r.returncode:
  (out/(pkg+'.log')).write_bytes(r.stdout)
  print(pkg,r.returncode,r.stdout.decode(errors='replace')[:450])
  raise SystemExit(1)
 marker.write_bytes(key.digest())
 print(pkg)
with futures.ThreadPoolExecutor(max_workers=3) as pool:
 pending={}
 while graph.is_active():
  for p in graph.get_ready():pending[pool.submit(build,p)]=p
  for task in futures.wait(pending,return_when=futures.FIRST_COMPLETED).done:
   task.result()
   graph.done(pending.pop(task))
subprocess.run(base+['-O2','--output-type=dylib','export.cj',*['out/lib'+p+'.a' for p in sorted(seen)],'-o','out/markit.wasm'],check=True)
