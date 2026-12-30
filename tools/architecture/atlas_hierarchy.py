"""Check AR02 containment against its source facts, independently of display order."""
from collections import defaultdict
import hashlib
import json
import re


def checked(raw, components, repositories, facts):
    index=json.loads(raw)
    def require(ok):
        if not ok:
            raise ValueError('unbound component hierarchy')
    require(index['schema']==1 and index['components']==hashlib.sha256(components).hexdigest())
    require(re.fullmatch('[a-f0-9]{64}',index['rules']))
    pins={p['repo']:p['commit'] for p in repositories}
    paths={p['repo']:set(p['files']) for p in repositories}
    leaves={}
    members=defaultdict(set)
    for f in facts:
        key=(f['repo'],f['subject'])
        if f['kind']=='component':
            require(key not in leaves)
            leaves[key]=f
        if f['status']=='declared':
            if f['kind']=='component':
                members[key].update(json.loads(f['attrs'].get('members','[]')))
            if f['kind']=='member':
                members[key].add(f['object'])
    for row in index['rows']:
        repo=row['repo']
        require(row['schema']==1 and row['rules']==index['rules'] and row['commit']==pins.pop(repo))
        require(re.fullmatch('[a-f0-9]{64}',row['revision']))
        ownership=defaultdict(list)
        dirs={}
        for i,n in enumerate(row['nodes']):
            path=n['path']
            if 'fact' not in n:
                parent=dirs[path.rsplit('/',1)[0]] if '/' in path else None
                require(path not in dirs and n['parent']==parent and n['kind']==('subsystem' if parent is None else 'group'))
                require(n['sample'] in paths[repo] and (not path or n['sample'].startswith(path+'/')))
                dirs[path]=i
            else:
                key=(repo,n['fact'])
                f=leaves.pop(key)
                ev=f['evidence'][0]['file']
                require(ev['config']==row['config'] and path==ev['path'].rpartition('/')[0] and n['parent']==dirs[path])
                require(n['kind']==('package' if f['attrs'].get('kind')=='package' else 'component'))
                for filename in members[key]:
                    require(filename in paths[repo])
                    ownership[filename].append(i)
        require(row['shared']==[[k,v] for k,v in sorted(ownership.items()) if len(v)>1])
    require(not leaves and not pins)
    return index['rows']
