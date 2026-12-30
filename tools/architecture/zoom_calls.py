"""Replay prior cross-repository candidates against frozen sources for the map.
Usage: python3 tools/architecture/zoom_calls.py INPUT ROWS.json VERIFIED.json OUTPUT.json

Only publish the limited source claim returned by the existing code validators.
An unmatched historical observation retains both old pins, never mixed versions.
"""
import collections
import hashlib
import json
from pathlib import Path
import re
import subprocess
import sys

VERIFY = """
import {verifyCode} from './dev-verify-code.mjs'
import {assessCall} from './dev-verify-calls.mjs'
import {readFileSync} from 'node:fs'
const {files,rows}=JSON.parse(readFileSync(0,'utf8'))
const read = ({repo,path})=>files[repo+'\\0'+path]
const out=[]
for(const row of rows) {
 const result = row.kind==='call' ? await assessCall(row,read) : {claim:await verifyCode(row,read)}
 out.push(result)
}
console.log(JSON.stringify(out))
"""
LABELS = {'call':'调用点与声明','protocol':'协议','include':'头文件引用','type':'类型引用',
          'layout':'内存布局','ffi':'外部符号'}

def key(row):
    return (row['kind'], *(row[side][field] for side in ('from','to')
                          for field in ('repo','commit','path','digest','start','end','excerpt')))

def export(root, rows_path, results_path, output):
    snapshot=json.loads((root/'snapshot.json').read_bytes())
    commits={r['repo']:r['commit'] for r in snapshot['repositories']}
    rows=json.loads(rows_path.read_bytes())
    previous={r['repo']:r['commit'] for r in rows['pins']}
    old={key(r):r for r in json.loads(results_path.read_bytes())['items']
         if r['from']['repo']!=r['to']['repo']}
    historic, current=[], []
    wanted={(e['repo'],e['path']) for r in rows['items'] for e in (r['from'],r['to'])}
    files={}
    digest=hashlib.sha256()
    with (root/'catalog.jsonl').open('rb') as stream,(root/'inputs.bin').open('rb') as blob:
        for raw in stream:
            digest.update(raw)
            record=json.loads(raw)
            f=record['file']
            repo,path=f['repo'],f['path']
            if (repo,path) not in wanted and not (repo in previous and path.startswith('include/') and path.endswith('.h')):
                continue
            if f['commit']!=commits[repo]:
                raise ValueError('catalog revision mismatch')
            if record.get('offset') is None:
                continue
            blob.seek(record['offset'])
            data=blob.read(record['size'])
            if hashlib.sha256(data).hexdigest()!=record['hash']:
                raise ValueError('content mismatch')
            try:
                files[repo+'\0'+path]=data.decode()
            except UnicodeDecodeError:
                continue
    if digest.hexdigest()!=snapshot['catalog']:
        raise ValueError('catalog mismatch')

    def relocate(e):
        repo,path=e['repo'],e['path']
        if previous[repo]!=e['commit']:
            raise ValueError('unbound candidate')
        content=files.get(repo+'\0'+path)
        if content is None:
            return
        fingerprint=hashlib.sha256(content.encode()).hexdigest()
        start=e['start']
        if fingerprint!=e['digest']:
            # Relocate an exact complete excerpt only when unique in the file.
            material='\n'+content.replace('\r\n','\n')+'\n'
            needle='\n'+e['excerpt']+'\n'
            pos=material.find(needle)
            if pos<0 or pos!=material.rfind(needle):
                return
            start=1+material.count('\n',0,pos)
        return dict(e,start=start,end=start+e['end']-e['start'],commit=commits[repo],digest=fingerprint)

    def protocol_claim(claim,source):
        # Header line numbers are historical too. Refresh the locator before
        # the validator checks the package map, named constant and declaration.
        m=re.search(r' · ([\w./+-]+):\d+$',claim)
        pair=re.match(r'\s*\{\s*(\w+)\s*,',source['excerpt'])
        if not m or not pair:
            return claim
        header=files.get(source['repo']+'\0'+m[1],'')
        matches=list(re.finditer(r'\b(?:const|constexpr)\s+(?:std::string|auto)\s+'+
                                 re.escape(pair[1])+r'\s*=',header))
        if len(matches)!=1:
            return claim[:m.start()]
        return claim[:m.end(1)]+':'+str(1+header.count('\n',0,matches[0].start()))

    seen=set()
    for row in rows['items']:
        if row['from']['repo']==row['to']['repo']:
            continue
        a,b=relocate(row['from']),relocate(row['to'])
        sources=[a] if a else []
        if not a and b and row['kind']=='call':
            # A repeated whole call statement may now occur at other lines.
            # Recheck each occurrence on its own AST. Never assume that the
            # historical occurrence moved to any one of these new sites.
            p=row['from']
            body=files.get(p['repo']+'\0'+p['path'],'')
            fingerprint=hashlib.sha256(body.encode()).hexdigest()
            sources=[dict(p,start=i,end=i,digest=fingerprint,commit=commits[p['repo']])
                     for i,line in enumerate(body.split('\n'),1) if line.rstrip('\r')==p['excerpt']]
        if not sources or not b:
            historic.append(old[key(row)])
            continue
        for source in sources:
            updated={**row,'from':source,'to':b}
            if row['kind']=='protocol':
                updated['claim']=protocol_claim(row['claim'],source)
            identity=key(updated)
            if identity not in seen:
                current.append(updated)
                seen.add(identity)
    verdicts=json.loads(subprocess.check_output(['node','--input-type=module','-e',VERIFY],
                      cwd=Path(__file__).resolve().parents[2]/'apps/desktop/tools',
                      input=json.dumps(dict(files=files,rows=current)).encode()))
    links=[]
    for row,v in zip(current,verdicts,strict=True):
        if v.get('claim'):
            row.update(status='verified',claim=v['claim'])
        else:
            row.update(status='candidate')
            if v.get('reason'):
                row['claim']+=' · '+v['reason']
    for row in current+historic:
        a,b=row['from'],row['to']
        kind=row['kind']
        links.append({'source':a['repo'],'from':a['path'],'line':a['start'],
                      'target':b['repo'],'to':b['path'],'endLine':b['start'],
                      'kind':'call' if kind=='call' else 'interface','status':row['status'],
                      'resource':LABELS[kind]+' · '+row['claim'],'text':a['excerpt'],'targetText':b['excerpt'],
                      'sourceCommit':a['commit'],'targetCommit':b['commit']})
    output.write_text(json.dumps(links,ensure_ascii=False,separators=(',',':')))
    for label,group in [('current',current),('historical',historic)]:
        print(label,len(group),collections.Counter((r['kind'],r['status']) for r in group))

if __name__=='__main__':
    export(*map(Path,sys.argv[1:]))
