"""Export read-only repository maps from sealed architecture and citation releases.

Usage: export_atlas.py INPUT INDEX_DIR GIT_ARCHIVES OUTPUT.atlas.gz [--evidence]
Cited files and declared supporting documents are bundled. Other files remain searchable by path.
"""
import argparse
import hashlib
import gzip
import json
from pathlib import Path
import re

from atlas_sources import source_text
from atlas_context import offer
import tempfile
import zoom_docs
import zoom_calls


def scoped_imports(rows, facts):
    # Repository uniqueness cannot resolve packages repeated in independent
    # directory/configuration roots. Keep the observed occurrence as a candidate.
    declarations={}
    for f in facts:
        if f['kind']=='component' and f['attrs'].get('kind')=='package' and f['status']=='declared':
            key=(f['repo'],f['object'])
            declarations.setdefault(key,{})[f['subject']]=set(json.loads(f['attrs'].get('members','[]')))
    for edge in rows:
        name=edge['resource'].partition(' · ')[2].rpartition('.')[0]
        roots=declarations.get((edge['target'],name),{})
        if len(roots)!=1 or edge['to'] not in next(iter(roots.values())):
            edge=dict(edge,status='candidate',gap='ambiguous-package-root' if len(roots)>1 else 'missing-package-root')
        yield edge


def package(root, run, history, output, evidence=False):
    metadata=(root/'snapshot.json').read_bytes()
    frozen=json.loads(metadata)
    raw=(run/'contracts.json').read_bytes()
    model=json.loads(raw)
    hook=root/'hook-inputs.json'
    if (model['schema']!=1 or model['catalog']!=frozen['catalog']
        or model['snapshot']!=hashlib.sha256(metadata).hexdigest()
        or model['inputs']!=hashlib.sha256(hook.read_bytes() if hook.exists() else b'').hexdigest()):
        raise ValueError('stale contract index')
    repos={r['repo']:dict(repo=r['repo'],commit=r['commit'],web=r['url'].rstrip('/').removesuffix('.git'),files=[])
           for r in frozen['repositories']}
    if len(repos)!=len(frozen['repositories']):
        raise ValueError('duplicate repository')
    context=[]
    anchors={}
    with_hierarchy=(run/'hierarchy.json').exists()
    has_components=(run/'components.json').exists()
    catalog=hashlib.sha256()
    with (root/'catalog.jsonl').open('rb') as stream:
        for line in stream:
            catalog.update(line)
            item=json.loads(line)
            f=item['file']
            repo=repos[f['repo']]
            if with_hierarchy and item.get('offset') is not None:
                offer(anchors,f)
            path=f['path']
            leaf=path.split('/')[-1]
            at_root='/' not in path
            if has_components and item.get('offset') is not None and (at_root and (leaf.lower().startswith(('readme','build.')) or
                leaf in ('CMakeLists.txt','Cargo.toml','cjpm.toml','Makefile','bundle.json','BUILD.gn','package.json','.pre-commit-hooks.yaml')) or
                path.startswith(('doc/','docs/','doc_en/')) and path.endswith(('.md','.rst'))):
                context.append([f['repo'],f['commit'],path])
            if repo['commit']!=f['commit']:
                raise ValueError('mixed revision')
            repo['files'].append(f['path'])
    if anchors:
        context=sorted({tuple(k) for k in context}|{pair[1] for pair in anchors.values()})
    if catalog.hexdigest()!=model['catalog']:
        raise ValueError('catalog mismatch')
    snapshot=dict(repositories=list(repos.values()),links=[])
    pins = {r['repo']:r['commit'] for r in snapshot['repositories']}
    paths = {r['repo']:set(r['files']) for r in snapshot['repositories']}
    for r in snapshot['repositories']:
        r.pop('preview',None)
        # Keep only the hosting namespace, never credentials, query or fragment.
        from urllib.parse import urlsplit
        url=urlsplit(r.pop('web',''))
        parts=url.path.strip('/').split('/')
        if url.hostname and len(parts)>=2 and url.scheme in ('https','http','ssh','git'):
            r['web']=f'{url.scheme}://{url.hostname}/{parts[0]}/{parts[-1]}'
    # Generated indexes only. A withdrawn relationship must not survive via
    # a previous viewer export. Preserve original revision pairs for history.
    release=hashlib.sha256(raw)
    layers=[model['links']]
    semantic=run/'semantic.json'
    if semantic.exists():
        payload=semantic.read_bytes()
        derived=json.loads(payload)
        if derived.get('scope')!='catalog' or any(derived.get(k)!=model[k] for k in ('schema','catalog','snapshot','inputs','rules')):
            raise ValueError('stale semantic index')
        release.update(hashlib.sha256(payload).digest())
        for edge in derived['links']:
            if any(edge[side+'Commit']!=pins[edge[side]] for side in ('source','target')):
                raise ValueError('semantic revision mismatch')
        layers.append(derived['links'])
    imports=run/'component-imports.json'
    if imports.exists():
        payload=imports.read_bytes()
        local=json.loads(payload)
        if local.get('scope')!='imports' or any(local[k]!=model[k] for k in ('schema','catalog','snapshot')):
            raise ValueError('stale local imports')
        if any(e['source']!=e['target'] or e['sourceCommit']!=pins[e['source']] or e['targetCommit']!=e['sourceCommit'] or
               e['kind']!='interface' or e['relation']!='导入声明' for e in local['links']):
            raise ValueError('unbound local import')
        release.update(hashlib.sha256(payload).digest())
        release.update(b'ar02-local-ownership/1')
    components=run/'components.json'
    if components.exists():
        payload=components.read_bytes()
        ar=json.loads(payload)
        if ar.get('scope')!='AR02' or any(ar[k]!=model[k] for k in ('schema','catalog','snapshot')):
            raise ValueError('stale component index')
        release.update(hashlib.sha256(payload).digest())
        tree=run/'subdirectories.json'
        if tree.exists():
            part=tree.read_bytes()
            dirs=json.loads(part)
            if dirs.get('scope')!='AR02' or any(dirs[k]!=model[k] for k in ('schema','catalog','snapshot')):
                raise ValueError('stale subdirectory index')
            ar['facts'].extend(dirs['facts'])
            release.update(hashlib.sha256(part).digest())
        snapshot['architecture']=ar['facts']
        snapshot['support']=context
        release.update(hashlib.sha256(json.dumps(context,separators=(',',':')).encode()).digest())
        for fact in ar['facts']:
            repo=fact['repo']
            if fact['stage']!='AR02' or not fact['evidence']:
                raise ValueError('missing declaration')
            for item in fact['evidence']:
                loc=item['file']
                if loc['repo']!=repo or loc['commit']!=pins[repo] or loc['path'] not in paths[repo]:
                    raise ValueError('unbound component')
            if not set(json.loads(fact['attrs'].get('members','[]')))<=paths[repo]:
                raise ValueError('missing component member')
    hierarchy=run/'hierarchy.json'
    if hierarchy.exists():
        from atlas_hierarchy import checked
        raw_hierarchy=hierarchy.read_bytes()
        release.update(hashlib.sha256(raw_hierarchy).digest())
        snapshot['hierarchy']=checked(raw_hierarchy,components.read_bytes(),snapshot['repositories'],snapshot['architecture'])
    if imports.exists():
        layers.append(scoped_imports(local['links'],snapshot.get('architecture',[])))
    if evidence:
        with tempfile.TemporaryDirectory() as tmp:
            calls,docs=Path(tmp)/'calls.json',Path(tmp)/'docs.json'
            zoom_calls.export(root,history/'user-code-rows.json',history/'user-code-verified.json',calls)
            zoom_docs.project(history,snapshot,root,docs)
            for file in (calls,docs):
                data=file.read_bytes()
                release.update(hashlib.sha256(data).digest())
                layers.append(json.loads(data))
    snapshot['release']=release.hexdigest()
    for layer in layers:
        for edge in layer:
            if edge['status'] not in ('candidate','verified') or edge['kind'] not in ('docs','doccode','interface','call','gn-external'):
                raise ValueError('unsupported edge')
            for side, path in [('source','from'),('target','to')]:
                if (edge[path] not in paths[edge[side]] or not re.fullmatch('[a-f0-9]{40}|[a-f0-9]{64}',edge[side+'Commit'])
                    or not re.fullmatch('[A-Za-z0-9_.-]+',edge[side]) or edge[side] in ('.','..') or '\n' in edge[path]):
                    raise ValueError('unbound endpoint')
            snapshot['links'].append(dict(edge,count=1))
    snapshot['texts'] = source_text(root,history,snapshot)
    snapshot['schema'] = 'triai.atlas/1'
    for row in snapshot['links']:
        for side,path,line,text in [('source','from','line','text'),('target','to','endLine','targetText')]:
            k = '/'.join([row[side],row[side+'Commit'],row[path]])
            q = row[text].replace('\r\n','\n')
            first = row[line]-1
            if first < 0 or not q.strip() or q.strip() not in '\n'.join(snapshot['texts'][k].split('\n')[first:first+q.count('\n')+1]):
                raise ValueError((k,first,q[:60]))
    for fact in snapshot.get('architecture',[]):
        for item in fact['evidence']:
            loc=item['file']
            body=snapshot['texts']['/'.join([loc['repo'],loc['commit'],loc['path']])]
            quote=item['text'].replace('\r\n','\n')
            start=item['line']-1
            if start<0 or not quote.strip() or quote not in '\n'.join(body.split('\n')[start:start+quote.count('\n')+1]):
                raise ValueError(('component source mismatch',loc,start))
    with gzip.open(output,'xt',encoding='utf8',compresslevel=4) as dest:
        json.dump(snapshot,dest,ensure_ascii=False,separators=(',',':'))
    print(snapshot['release'],len(pins),len(snapshot['links']),len(snapshot['texts']))


if __name__=='__main__':
    parser=argparse.ArgumentParser(description=__doc__)
    for name in ('root','run','history','output'):
        parser.add_argument(name,type=Path)
    parser.add_argument('--evidence',action='store_true',help='Revalidate existing code and document evidence')
    package(**vars(parser.parse_args()))
