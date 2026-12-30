"""Lock public HTTPS branch selections, then freeze immutable Git object bytes.

No working trees, repository commands, credentials, submodule or LFS fetching.
Pass previously trusted bare mirrors only as --reference local object caches.
freeze LIST LOCK CACHE INPUT RECEIPT [--reference BARE_OR_DIRECTORY]
replay LOCK CACHE NEW_INPUT NEW_RECEIPT  (requires mirrors and their alternates)
verify LOCK INPUT RECEIPT  (requires no Git objects, network or working trees)
A new receipt records local digests. Preserve the original receipt separately
to detect subsequent changes. The snapshot intentionally omits Git history.
"""
import argparse, hashlib, json, os, re, subprocess
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
from urllib.parse import urlsplit

ENV=dict(PATH=os.environ['PATH'], GIT_TERMINAL_PROMPT='0', GIT_ALLOW_PROTOCOL='https',
         GIT_CONFIG_GLOBAL=os.devnull, GIT_CONFIG_NOSYSTEM='1', GIT_NO_LAZY_FETCH='1',
         GIT_NO_REPLACE_OBJECTS='1', LC_ALL='C')

def sha(b):
    return hashlib.sha256(b).hexdigest()

def git(*args, repo=None):
    cmd=['git','-c','credential.helper=','-c','http.followRedirects=false',
         '-c','core.hooksPath=/dev/null','-c','gc.auto=0']
    if repo is not None:
        cmd.append('--git-dir='+str(repo))
    return subprocess.check_output(cmd+list(args),env=ENV,timeout=600)

def verify(row):
    if not all(isinstance(row[k],str) and row[k] for k in ('name','url','branch')):
        raise ValueError('missing selection')
    url=urlsplit(row['url'])
    if url.scheme!='https' or not url.hostname or url.username is not None or url.query or url.fragment or any(c.isspace() for c in row['url']):
        raise ValueError('expected public HTTPS remote without credentials')

def resolve(row):
    verify(row)
    git('check-ref-format','refs/heads/'+row['branch'])
    branch=row['branch']
    raw=git('ls-remote','--symref',row['url'],'HEAD','refs/heads/'+branch)
    refs={}
    for line in raw.decode().splitlines():
        value,key=line.split('\t')
        if value.startswith('ref: '):
            refs['default']=value.removeprefix('ref: refs/heads/')
        else:
            refs[key]=value
    oid=refs.get('refs/heads/'+branch)
    if not oid:
        branch=refs['default']
        git('check-ref-format','refs/heads/'+branch)
        oid=refs['HEAD']
    if not re.fullmatch(r'(?:[0-9a-f]{40}|[0-9a-f]{64})',oid):
        raise ValueError('bad object id')
    return dict(name=row['name'],url=row['url'],requested_branch=row['branch'],branch=branch,
                commit=oid,advertisement=raw.decode(),advertisement_sha256=sha(raw))

def acquire(pin,cache,references):
    repo=cache/sha(pin['url'].encode())
    oid=pin['commit']
    if not repo.exists():
        git('init','--bare','-q','--template=',str(repo))
        for ref in references:
            try:
                remote=git('config','--get','remote.origin.url',repo=ref).decode().strip()
            except subprocess.CalledProcessError:
                continue
            if remote.rstrip('/').removesuffix('.git').casefold()!=pin['url'].rstrip('/').removesuffix('.git').casefold():
                continue
            if git('rev-parse','--is-shallow-repository',repo=ref).strip()!=b'false':
                continue
            objects=str((ref/'objects').resolve())
            if '\n' in objects or not Path(objects).is_dir():
                continue
            try:
                prior=git('rev-parse','--verify','--quiet','refs/heads/'+pin['branch'],repo=ref).decode().strip()
            except subprocess.CalledProcessError:
                continue
            (repo/'objects/info/alternates').write_text(objects+'\n')
            git('update-ref','refs/cache/previous',prior,repo=repo)
            break
    if not exists(repo,oid):
        flags=[] if (repo/'objects/info/alternates').is_file() else ['--depth=3']
        git('fetch','-q','--no-tags','--no-recurse-submodules',*flags,pin['url'],oid,repo=repo)
    tree=git('rev-parse','--verify',oid+'^{tree}',repo=repo).decode().strip()
    git('update-ref','refs/locked/'+oid,oid,repo=repo)
    print(pin['name'],oid,tree,flush=True)
    return dict(pin,tree=tree)

def exists(repo,oid):
    try:
        git('rev-parse','--verify','--quiet',oid+'^{commit}',repo=repo)
        return True
    except subprocess.CalledProcessError:
        return False

def manifest(pin,cache):
    repo=cache/sha(pin['url'].encode())
    names=git('ls-tree','-rz','--name-only',pin['commit'],repo=repo).split(b'\0')
    # Selecting every suffix, including the empty one, covers extensionless
    # build files, hidden files and data without any repository-specific list.
    extensions=sorted({Path(name.decode()).suffix.lower() for name in names if name})
    return dict(repo=pin['name'],commit=pin['commit'],tree=pin['tree'],git=str(repo),
                url=pin['url'],branch=pin['branch'],requested_branch=pin['requested_branch'],
                config='source-only; build flags, platform and applicability unconfirmed',
                extensions=extensions,scope=[],documents=True)

def archive(pins,cache,dest,online=False):
    import tempfile,sys
    sys.path.insert(0,str(Path(__file__).resolve().parents[1]/'alignment'))
    from capture import capture
    with tempfile.TemporaryDirectory(dir=dest.parent) as stage:
        manifest_path=Path(stage)/'manifest.json'
        manifest_path.write_text(json.dumps([manifest(p,cache) for p in pins]))
        capture(manifest_path, Path(stage)/'snapshot')
        from hook_inputs import capture_hooks
        capture_hooks(Path(stage)/'snapshot',cache,online)
        if dest.exists():
            raise FileExistsError(dest)
        (Path(stage)/'snapshot').rename(dest)

def check(ok,reason):
    if not ok:
        raise ValueError(reason)

def read_list(path):
    doc=json.loads(path.read_bytes())
    check(doc['schema_version']==2,'unsupported selection format')
    rows=doc['repositories']
    names={r['name'] for r in rows}
    check(rows and len(rows)==len(names),'duplicate or empty repository selection')
    for row in rows:
        check(not any(c in row['name'] for c in '/\r\n\x00'),'invalid repository name')
        verify(row)
    return doc

def validate(pin):
    raw=pin['advertisement']
    check(sha(raw.encode())==pin['advertisement_sha256'],'damaged remote evidence')
    refs=[line.split('\t') for line in raw.splitlines()]
    key='refs/heads/'+pin['branch']
    if pin['branch']==pin['requested_branch']:
        check([pin['commit'],key] in refs,'wrong branch pin')
    else:
        check(['ref: '+key,'HEAD'] in refs and [pin['commit'],'HEAD'] in refs
              and not any(k=='refs/heads/'+pin['requested_branch'] for _,k in refs),
              'unverified default branch')
    for obj in ('commit','tree'):
        check(re.fullmatch(r'(?:[0-9a-f]{40}|[0-9a-f]{64})',pin[obj]),'invalid object id')

def lock(selection,cache,references):
    # Serialize multiple selections of one URL to avoid racing its object store.
    groups={}
    for row in selection['repositories']:
        groups.setdefault(row['url'],[]).append(row)
    def checkout(rows):
        results=[]
        for row in rows:
            try:
                pin=acquire(resolve(row),cache,references)
                validate(pin)
                results.append(pin)
            except (subprocess.SubprocessError, KeyError, ValueError, OSError) as e:
                results.append(dict(name=row['name'],url=row['url'],branch=row['branch'],
                                    reason=type(e).__name__,status='unavailable'))
        return results
    with ThreadPoolExecutor(min(5,len(groups))) as workers:
        by_name={pin['name']:pin for group in workers.map(checkout,groups.values()) for pin in group}
    ordered=[by_name[r['name']] for r in selection['repositories']]
    doc=dict(schema_version=2,repositories=[p for p in ordered if 'commit' in p])
    unavailable=[p for p in ordered if 'commit' not in p]
    if unavailable:
        doc['unavailable']=unavailable
    return doc

def write(path,value):
    with path.open('x') as stream:
        json.dump(value,stream,indent=2)

def inspect(doc,directory):
    # Offline replay checks all byte ranges and Git blob identities, no Git
    # invocation or access to mirrors is needed. The trusted receipt separately
    # pins the complete catalog including non-regular paths.
    from collections import Counter
    snapshot=json.loads((directory/'snapshot.json').read_bytes())
    expected={p['name']:p for p in doc['repositories']}
    by_name={p['repo']:p for p in snapshot['repositories']}
    check(by_name.keys()==expected.keys() and len(by_name)==len(snapshot['repositories']),
          'selection mismatch')
    for name,pin in expected.items():
        validate(pin)
        for k in ('commit','tree','url','branch','requested_branch'):
            check(by_name[name][k]==pin[k],'release mismatch')
    counts=Counter()
    aggregate=hashlib.sha256()
    catalog=hashlib.sha256()
    content={r:hashlib.sha256() for r in expected}
    seen=set()
    with (directory/'inputs.bin').open('rb') as pack,(directory/'catalog.jsonl').open('rb') as rows:
        for raw in rows:
            catalog.update(raw)
            r=json.loads(raw)
            f=r['file']
            name=f['repo']
            key=(name,f['path'])
            check(key not in seen and f['commit']==expected[name]['commit'],'duplicate or stale file')
            seen.add(key)
            counts[name+'/'+r['role']]+=1
            content[name].update(raw)
            if r['role']=='non_regular':
                check('offset' not in r,'unexpected non-regular data')
                continue
            check(pack.tell()==r['offset'] and r['size']>=0,'noncontiguous archive')
            data=pack.read(r['size'])
            check(len(data)==r['size'] and sha(data)==r['hash'],'archive digest mismatch')
            digest=hashlib.new('sha1' if len(r['oid'])==40 else 'sha256')
            digest.update(b'blob %d\0'%len(data))
            digest.update(data)
            check(digest.hexdigest()==r['oid'],'git object mismatch')
            aggregate.update(data)
        check(not pack.read(1),'trailing bytes')
        size=pack.tell()
    check(snapshot['counts']==dict(counts) and snapshot['catalog']==catalog.hexdigest(),
          'catalog mismatch')
    return dict(schema='git-corpus/1',snapshot_sha256=sha((directory/'snapshot.json').read_bytes()),
                catalog_sha256=catalog.hexdigest(),bytes=size,inputs_sha256=aggregate.hexdigest(),
                files=len(seen),counts=dict(counts),per_repo_catalog_sha256={
                    name:digest.hexdigest() for name,digest in content.items()},
                unavailable=doc.get('unavailable',[]))

def main():
    p=argparse.ArgumentParser(description=__doc__)
    cmd=p.add_subparsers(required=True,dest='action')
    for action in ('freeze','replay','verify'):
        a=cmd.add_parser(action)
        a.add_argument('list' if action=='freeze' else 'lock',type=Path)
        if action=='freeze':
            a.add_argument('lock',type=Path)
            a.add_argument('--reference',type=Path,action='append',default=[],
                           help='trusted local bare Git cache or directory containing such caches')
        if action!='verify':
            a.add_argument('cache',type=Path)
        a.add_argument('directory',type=Path)
        a.add_argument('receipt',type=Path)
    opts=p.parse_args()
    if opts.action!='verify':
        if opts.directory.exists() or opts.receipt.exists():
            p.error('freeze/replay require fresh output paths')
        opts.cache.mkdir(exist_ok=True,parents=True)
        opts.directory.parent.mkdir(exist_ok=True,parents=True)
    if opts.action=='freeze':
        if opts.lock.exists():
            p.error('use replay for an existing lock')
        references=[]
        for ref in opts.reference:
            if (ref/'objects').is_dir():
                references.append(ref)
            else:
                references.extend(sorted(d for d in ref.iterdir() if (d/'objects').is_dir()))
        doc=lock(read_list(opts.list),opts.cache,references)
        write(opts.lock,doc)
    else:
        doc=read_list(opts.lock)
    for pin in doc['repositories']:
        validate(pin)
    check(bool(doc['repositories']),'no accessible repositories; see lock')
    if opts.action!='verify':
        archive(doc['repositories'],opts.cache,opts.directory,opts.action=='freeze')
    result=inspect(doc,opts.directory)
    hooks=opts.directory/'hook-inputs.json'
    if hooks.exists(): result['hook_inputs_sha256']=sha(hooks.read_bytes())
    result['lock_sha256']=sha(opts.lock.read_bytes())
    if opts.action=='verify' and opts.receipt.exists():
        check(result==json.loads(opts.receipt.read_bytes()),'receipt mismatch')
    else:
        write(opts.receipt,result)
    print(json.dumps(result,indent=2))

if __name__=='__main__':
    main()
