"""Audit a normal (no optional history layer) --atlas release and its offline map.

Usage: python3 tools/architecture/audit_atlas.py INPUT INDEX MAP.gz > audit.json
This only reads files. "open" counts producer observations, not recall.
"""
from collections import Counter, defaultdict
from pathlib import Path
import argparse
import gzip
import hashlib
import json


def check(value, message):
    if not value:
        raise ValueError(message)


def audit(root, run, package):
    metadata = (root/'snapshot.json').read_bytes()
    snapshot = json.loads(metadata)
    pins = {r['repo']: r['commit'] for r in snapshot['repositories']}
    with gzip.open(package, 'rb') as stream:
        payload = stream.read()
    size = len(payload)
    data = json.loads(payload)
    del payload
    check(data['schema'] == 'triai.atlas/1', 'unsupported atlas')
    check({r['repo']: r['commit'] for r in data['repositories']} == pins, 'pin mismatch')
    files = {r['repo']: set(r['files']) for r in data['repositories']}
    bodies = set(data['texts'])
    check(sum(len(r['files']) for r in data['repositories']) == sum(map(len,files.values())), 'duplicate files')
    def body(key, source):
        check(data['texts'][key] == source.decode('utf8').replace('\r\n','\n'), 'body mismatch '+key)
        bodies.remove(key)
    extra = root/'hook-inputs.json'
    hook = extra.read_bytes() if extra.exists() else b''
    nfiles, inventory = 0, hashlib.sha256()
    with (root/'catalog.jsonl').open('rb') as rows, (root/'inputs.bin').open('rb') as blob:
        for raw in rows:
            inventory.update(raw)
            x = json.loads(raw)
            f = x['file']
            key = '/'.join([f['repo'],f['commit'],f['path']])
            if key in bodies:
                blob.seek(x['offset'])
                source = blob.read(x['size'])
                check(hashlib.sha256(source).hexdigest() == x['hash'], 'content hash mismatch '+key)
                body(key,source)
            check(pins[f['repo']] == f['commit'], 'catalog pin mismatch')
            files[f['repo']].remove(f['path'])
            nfiles += 1
    if hook:
        for item in json.loads(hook)['manifests']:
            key = '/'.join([item['repo'],item['commit'],'.pre-commit-hooks.yaml'])
            if key in bodies:
                body(key,item['body'].encode())
    check(not bodies, 'unbound text')
    check(not any(files.values()), 'extra files outside catalog')
    check(inventory.hexdigest() == snapshot['catalog'], 'catalog hash')
    repos = {r: Counter() for r in pins}
    groups, pairs, total = defaultdict(Counter), defaultdict(Counter), Counter()
    layers, reasons, seen, at = {}, defaultdict(Counter), set(), 0
    for index in ('contracts', 'semantic', 'component-imports'):
        if index=='component-imports' and not (run/'component-imports.json').exists():
            continue
        raw = (run/(index+'.json')).read_bytes()
        obj = json.loads(raw)
        for key, want in [('catalog', snapshot['catalog']), ('snapshot', hashlib.sha256(metadata).hexdigest())]:
            check(obj[key] == want, index+' '+key+' mismatch')
        if index!='component-imports':
            check(hashlib.sha256(hook).hexdigest() == obj['inputs'], 'stale hook inputs')
        if index == 'contracts':
            release = hashlib.sha256(raw)
            rules = obj['rules']
        else:
            release.update(hashlib.sha256(raw).digest())
            if index!='component-imports':
                check(obj['rules'] == rules, 'mixed rules')
            else:
                check(obj['scope']=='imports', 'imports scope')
                release.update(b'ar02-local-ownership/1')
                roots=defaultdict(list)
                for f in data.get('architecture',[]):
                    if f['kind']=='component' and f['attrs'].get('kind')=='package' and f['status']=='declared':
                        roots[(f['repo'],f['object'])].append(set(json.loads(f['attrs'].get('members','[]'))))
        layers[index] = dict(bytes=len(raw), links=len(obj['links']), open=len(obj['open']))
        for miss in obj['open']:
            if isinstance(miss, list):
                reason, name = miss[-1], miss[0]
            else:
                reason, name = miss.get('reason', 'other'), miss.get('repo')
            reasons[index][str(reason)] += 1
            if name in repos:
                repos[name][index+'_open'] += 1
        for item in obj['links']:
            if index=='component-imports':
                name=item['resource'].split(' · ',1)[-1].rsplit('.',1)[0]
                choices=roots[(item['target'],name)]
                if len(choices)!=1 or item['to'] not in choices[0]:
                    reason='ambiguous-package-root' if len(choices)>1 else 'missing-package-root'
                    reasons[index][reason]+=1
                    item=dict(item,status='candidate',gap=reason)
            check(data['links'][at] == dict(item, count=1), f'projection mismatch at {at}')
            at += 1
            a, b, kind, status = item['source'], item['target'], item['kind'], item['status']
            check(status in ('verified','candidate'), 'status')
            total[status] += 1
            groups[kind][status] += 1
            groups[kind]['cross_'+status if a != b else 'same_'+status] += 1
            pairs[a+' → '+b][kind+'_'+status] += 1
            repos[a]['out_'+kind+'_'+status] += 1
            repos[b]['in_'+kind+'_'+status] += 1
            if a != b:
                for repo in [a, b]:
                    repos[repo]['cross_'+status] += 1
                    repos[repo]['cross'] += 1
            for side, path, line, text in [('source','from','line','text'),('target','to','endLine','targetText')]:
                key = '/'.join([item[side], item[side+'Commit'], item[path]])
                seen.add(key)
                check(key in data['texts'], 'absent text '+key)
            if index == 'component-imports':
                check(a==b and item['kind']=='interface' and item['relation']=='导入声明','unexpected import')
            if index != 'contracts':
                check(pins[a] == item['sourceCommit'] and pins[b] == item['targetCommit'], 'stale semantic')
    components=run/'components.json'
    if components.exists():
        raw=components.read_bytes()
        ar=json.loads(raw)
        release.update(hashlib.sha256(raw).digest())
        tree=run/'subdirectories.json'
        if tree.exists():
            part=tree.read_bytes()
            dirs=json.loads(part)
            check(all(ar[k]==dirs[k] for k in ('schema','scope','catalog','snapshot')),'stale subdirectory index')
            ar['facts'].extend(dirs['facts'])
            layers['subdirectories']=dict(rules=dirs['rules'],bytes=len(part))
            release.update(hashlib.sha256(part).digest())
        check(ar['catalog']==snapshot['catalog'] and ar['snapshot']==hashlib.sha256(metadata).hexdigest() and
              ar['scope']=='AR02' and ar['facts']==data.get('architecture'), 'component projection mismatch')
        support=data['support']
        release.update(hashlib.sha256(json.dumps(support,separators=(',',':')).encode()).digest())
        for repo,commit,path in support:
            check(pins[repo]==commit,'stale supporting text')
            seen.add('/'.join([repo,commit,path]))
        layers['components']=dict(support=len(support),bytes=len(raw),rules=ar['rules'],counts=Counter(f['kind'] for f in ar['facts']))
        for row in ar['facts']:
            repos[row['repo']]['AR02_'+row['kind']]+=1
            for item in row['evidence']:
                loc=item['file']
                key='/'.join([loc['repo'],loc['commit'],loc['path']])
                seen.add(key)
                check(pins[row['repo']]==loc['commit'] and loc['repo']==row['repo'], 'stale component')
                line=item['line']-1
                q=item['text'].replace('\r\n','\n')
                check(line>=0 and q.strip() and q in '\n'.join(data['texts'][key].split('\n')[line:line+1+q.count('\n')]), 'bad component quote')
    else:
        check('architecture' not in data,'extra component layer')
    hierarchy=run/'hierarchy.json'
    if hierarchy.exists():
        from atlas_hierarchy import checked
        payload=hierarchy.read_bytes()
        release.update(hashlib.sha256(payload).digest())
        rows=checked(payload,components.read_bytes(),data['repositories'],data['architecture'])
        check(rows==data.get('hierarchy'),'hierarchy projection mismatch')
        layers['hierarchy']=dict(bytes=len(payload),repositories=len(rows),
                                counts=Counter(n['kind'] for row in rows for n in row['nodes']),
                                shared=sum(len(row['shared']) for row in rows))
    else:
        check('hierarchy' not in data,'extra hierarchy layer')
    check(release.hexdigest() == data['release'], 'release mismatch')
    check(at == len(data['links']), 'unexpected links')
    check(seen == set(data['texts']), 'unused texts')
    return dict(release=data['release'], rules=rules, compressed=package.stat().st_size,
                decoded=size, layers=layers,
                repositories=len(pins), files=nfiles, sources=len(seen), totals=total,
                by_kind=groups, open_reasons=reasons,
                no_cross=[r for r,c in repos.items() if not c['cross']],
                no_verified_cross=[r for r,c in repos.items() if not c['cross_verified']],
                by_repo=repos, by_pair=pairs)


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ('root', 'run', 'package'):
        parser.add_argument(name, type=Path)
    result = audit(**vars(parser.parse_args()))
    print(json.dumps(result, ensure_ascii=False, indent=2, sort_keys=True))
