"""Darwin VA1 offline process. The production process never sees the reference directory."""
from pathlib import Path
import json, subprocess,sys,hashlib,os
def digest(p):
    with open(p,'rb') as f:
        h=hashlib.sha256()
        for b in iter(lambda:f.read(1<<20),b''): h.update(b)
        return h.hexdigest()
def run(binary,inputs,writable,args,log):
    paths=[Path(p).resolve() for p in [binary,*inputs]]
    profile='''(version 1)
(deny default)
(allow sysctl-read mach-lookup file-read-metadata)
(allow file-read* (literal "/") (subpath "/usr/lib") (subpath "/System/Library") (subpath "/dev") (subpath "/private/var/db/timezone"))
'''
    for p in paths:
        profile+='(allow file-read* (subpath '+json.dumps(str(p))+'))\n'
    for p in writable:
        profile+='(allow file-read* file-write* (subpath '+json.dumps(str(Path(p).resolve()))+'))\n'
    profile+='(allow process-exec (literal '+json.dumps(str(paths[0]))+'))'
    command=['/usr/bin/sandbox-exec','-p',profile,str(paths[0]),*map(str,args)]
    Path(str(log)+'.command.json').write_text(json.dumps(command))
    with open(str(log)+'.out','wb') as out,open(str(log)+'.log','wb') as err:
        subprocess.run(['/usr/bin/time','-l',*command],cwd='/',env={'LANG':'C'},stdout=out,stderr=err,check=True)
if __name__=='__main__':
    binary,src,base,calls,cache,root,log=map(lambda p:Path(p).resolve(),sys.argv[1:])
    cache.mkdir(exist_ok=True)
    run(binary,[src,base,calls],[cache,root],['build',src,base,calls,cache,root],log)
