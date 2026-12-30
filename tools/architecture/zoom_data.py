"""Build a path-only viewer projection using the frozen catalog and bilateral evidence.
No repository content is executed. Only direct, verified, cross-repository
contracts are drawn. The source manifest and exported label are not calls.
"""
import collections
import hashlib
import json
import mmap
from pathlib import Path
import sys

def export(root, run, output):
    snapshot=json.loads((root/'snapshot.json').read_bytes())
    stats=json.loads((run/'stats.json').read_bytes())
    header=json.loads((run/'overview.json').read_bytes())
    binding={r['repo']:dict(repo=r['repo'],commit=r['commit'],files=[]) for r in header['repositories']}
    for pin in snapshot['repositories']:
        if pin['url'].startswith('https://') and pin['commit']==binding[pin['repo']]['commit']:
            binding[pin['repo']]['web']=pin['url'].rstrip('/').removesuffix('.git')
    catalog=hashlib.sha256()
    locations={}
    lengths={}
    examples=collections.defaultdict(list)
    with (root/'catalog.jsonl').open('rb') as stream:
        for raw in stream:
            catalog.update(raw)
            entry=json.loads(raw)
            f=entry['file']
            repo=binding[f['repo']]
            if repo['commit']!=f['commit']: raise ValueError('mixed revisions')
            repo['files'].append(f['path'])
            locations[f['repo'],f['path']]=entry.get('offset')
            lengths[f['repo'],f['path']]=entry.get('size')
            if entry['role'] in ('source','document') and 0 < entry.get('size',0) <= 1<<20:
                examples[f['repo']].append(f['path'])
    if snapshot['catalog']!=catalog.hexdigest() or stats['release']!=header['release']:
        raise ValueError('projection and source mismatch')
    expected=hashlib.sha256(json.dumps([header['rules'],catalog.hexdigest()],separators=(',',':')).encode()).hexdigest()
    if expected!=header['release']: raise ValueError('unbound release')
    paths={k:set(v['files']) for k,v in binding.items()}
    expected_links=collections.Counter()
    for edge in header['edges']:
        if edge['status']=='verified':
            expected_links[edge['source'],edge['target'],edge['kind']]+=edge['total']
    links=[]
    def line_text(e):
        repo,path=e['file']['repo'],e['file']['path']
        base=locations[repo,path]
        preview=binding[repo].setdefault('preview',{})
        if output and path not in preview:
            a=max(0,e['start']-8192)
            blobs.seek(base+a)
            body=blobs.read(min(lengths[repo,path]-a,16384))
            rel=e['start']-a
            left=body[:rel].split(b'\n')[:-1]
            first=max(0,len(left)-8,int(a>0))
            lines=body.split(b'\n')[first:len(left)+9]
            preview[path]={'line':e['line']-len(left)+first,'lines':[x.decode('utf8','replace')[:200].rstrip() for x in lines]}
        start=max(0,e['start']-96)
        blobs.seek(base+start)
        if blobs.read(e['end']-start)[e['start']-start:]!=e['text'].encode():
            raise ValueError('stale evidence')
        blobs.seek(base+start)
        context=blobs.read(min(380,lengths[e['file']['repo'],e['file']['path']]-start))
        before=context[:e['start']-start].split(b'\n')[-1]
        after=context[e['start']-start:].split(b'\n')[0]
        return (before+after).decode('utf8','replace').strip()[:240]
    with (root/'inputs.bin').open('rb') as blobs, (run/'architecture.json').open('rb') as raw, mmap.mmap(raw.fileno(),0,access=mmap.ACCESS_READ) as data:
        if not data[:120].startswith(b'{"release":"'+expected.encode()+b'"'): raise ValueError('mixed projection')
        # The compact Rust record layout uses unescaped structural keys. Match
        # only those keys, then deserialize the entire fact before examining it.
        marker=b'{"stage":"AR04","kind":"contract",'
        pos=data.find(marker)
        while pos>=0:
            end=data.find(b'},{"stage":',pos+len(marker))
            if end<0: end=data.index(b'}],"edges":',pos)
            if data.find(b'"status":"verified",',pos,end)>=0:
                row=json.loads(data[pos:end+1])
                src,dst=row['repo'],row['target_repo']
                if row['status']=='verified' and dst and dst!=src and not row['gap']:
                    evidence=row['evidence']
                    for e in evidence:
                        f=e['file']
                        if f['commit']!=binding[f['repo']]['commit'] or f['path'] not in paths[f['repo']]:
                            raise ValueError('unbound evidence')
                    left=next(e for e in evidence if e['file']['repo']==src)
                    right=next(e for e in reversed(evidence) if e['file']['repo']==dst)
                    kind=row['attrs']['resource_kind']
                    links.append({'source':src,'from':left['file']['path'],'line':left['line'],
                        'target':dst,'to':right['file']['path'],'endLine':right['line'],
                        'kind':kind,'count':1,'resource':row['attrs'].get('resource',''),
                        'text':line_text(left),'targetText':line_text(right),
                        'sourceSpan':[left['start'],left['end']],'targetSpan':[right['start'],right['end']]})
                    expected_links[src,dst,kind]-=1
            pos=end+2
            if not data[pos:pos+len(marker)]==marker: break
        # Keep a bounded, deterministic set of offline file previews for
        # repositories with no verified edge. No paths or edges are invented.
        for repo,paths0 in (examples.items() if output else []):
            preview=binding[repo].setdefault('preview',{})
            for path in sorted(paths0,key=lambda x:(x.count('/'),x))[:96]:
                if path in preview: continue
                blobs.seek(locations[repo,path])
                body=blobs.read(min(16384,lengths[repo,path])).decode('utf8','ignore')
                preview[path]={'line':1,'lines':[x[:200] for x in body.splitlines()[:17]]}
    if any(expected_links.values()): raise ValueError('cross-repository support mismatch')
    if not output:
        return dict(release=expected,repositories=list(binding.values()),links=links)
    with output.open('x') as stream:
        json.dump(dict(release=expected,repositories=list(binding.values()),links=links),stream,separators=(',',':'),ensure_ascii=False)
    print(len(binding),sum(map(len,paths.values())),len(links))
if __name__=='__main__':
    export(*map(Path,sys.argv[1:]))
