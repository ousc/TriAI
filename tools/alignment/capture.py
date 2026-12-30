"""Freeze the source selection for S14. No checkout, network or repository commands."""
import hashlib, json, os, pathlib, subprocess, sys
from collections import Counter
def capture(manifest, output):
    output.mkdir(parents=True,exist_ok=False)
    pins=sorted(json.loads(manifest.read_bytes()),key=lambda x:x['repo'])
    assert len({x['repo'] for x in pins})==len(pins)
    counts=Counter()
    with (output/'inputs.bin').open('wb') as pack,(output/'catalog.jsonl').open('w') as catalog:
        for source in pins:
            pin=source.copy()
            repo=pin.pop('git')
            cmd=['git','--no-replace-objects','--git-dir='+repo]
            env=dict(PATH=os.environ['PATH'],GIT_CONFIG_NOSYSTEM='1',GIT_CONFIG_GLOBAL=os.devnull,GIT_NO_LAZY_FETCH='1',GIT_ALLOW_PROTOCOL='')
            def run(*args):
                return subprocess.check_output(cmd+list(args),env=env)
            commit=pin['commit']
            if len(commit) not in (40,64) or not all(c in 'abcdef0123456789' for c in commit):raise ValueError('bad commit')
            if run('rev-parse',commit+'^{tree}').decode().strip()!=pin['tree']:raise ValueError('tree changed')
            proc=subprocess.Popen(cmd+['cat-file','--batch'],stdin=subprocess.PIPE,stdout=subprocess.PIPE,env=env)
            try:
                for raw in run('ls-tree','-rz',commit).split(b'\0'):
                    if not raw:continue
                    meta,path=raw.split(b'\t',1)
                    mode,kind,oid=meta.split()
                    path=path.decode()
                    role='other'
                    if mode not in (b'100644',b'100755'):role='non_regular'
                    elif pin['scope'] and not any(path.startswith(d.rstrip('/')+'/') for d in pin['scope']):role='outside_scope'
                    elif pin.get('documents') and path.lower().endswith(('.md','.markdown','.mdx')):role='document'
                    elif pathlib.PurePosixPath(path).suffix.lower() in pin['extensions']:role='source'
                    record=dict(file=dict(repo=pin['repo'],commit=commit,path=path,config=pin['config']),oid=oid.decode())
                    if role in ('document','source'):
                        proc.stdin.write(oid+b'\n');proc.stdin.flush()
                        actual,typ,length=proc.stdout.readline().split()
                        if actual!=oid or typ!=b'blob':raise ValueError('object mismatch')
                        data=proc.stdout.read(int(length))
                        if proc.stdout.read(1)!=b'\n' or len(data)!=int(length):raise EOFError()
                        if hashlib.new('sha1' if len(oid)==40 else 'sha256',b'blob '+length+b'\0'+data).hexdigest()!=oid.decode():raise ValueError('digest mismatch')
                        try:data.decode()
                        except UnicodeDecodeError:role='encoding'
                        if b'\0' in data:role='binary'
                        record.update(offset=pack.tell(),size=len(data),hash=hashlib.sha256(data).hexdigest())
                        pack.write(data)
                    counts[(pin['repo'],role)]+=1
                    print(json.dumps(dict(record,role=role),ensure_ascii=False,separators=(',',':')),file=catalog)
            finally:
                proc.stdin.close()
                if proc.wait():raise RuntimeError('git cat-file failed')
            print(pin['repo'],sum(n for (r,k),n in counts.items() if r==pin['repo']),pack.tell(),flush=True)
    (output/'snapshot.json').write_text(json.dumps(dict(repositories=[{k:v for k,v in p.items() if k!='git'} for p in pins],counts={r+'/'+k:v for (r,k),v in counts.items()},catalog=hashlib.sha256((output/'catalog.jsonl').read_bytes()).hexdigest()),indent=2))
if __name__=='__main__':capture(*map(pathlib.Path,sys.argv[1:]))
