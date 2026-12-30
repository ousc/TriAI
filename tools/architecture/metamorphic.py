"""Independent AR1 black-box experiments on macOS. No model or live repository access.

python3 tools/architecture/metamorphic.py BINARY ARCHIVE_ROOT NEW_DIRECTORY
ARCHIVE_ROOT contains freeze.py's locked.json and mirror/. Synthetic Git commits
are produced locally; real history snapshots use immutable existing Git objects.
All expected observations live outside the production sandbox.
"""
import argparse
import copy
import hashlib
import json
import os
from pathlib import Path
import random
import shutil
import subprocess
import sys
import time
from collections import Counter

sys.dont_write_bytecode = True
import freeze

HERE = Path(__file__).resolve()
NAMES = [
    "rename repositories", "relocate repository roots", "relocate workspace",
    "move source and update references", "rename locals and an internal function",
    "reorganize component directory", "second target sharing source",
    "multiple consumers", "unrelated namesake", "mutually exclusive reverse dependency",
    "withdraw one and then all supports", "change search precedence",
    "copy then delete", "test-only dependency", "documentation only",
    "implementation only", "withdraw runtime coverage claim",
    "disconnected intermediate ports",
]
CMAKE = 'CMakeLists.txt'
CLIENT = 'reader'
LIB = 'codec'
A, B, C = 'frontend', 'provider', 'separate'
PORTS = ('encode_word', 'decode_word')
DECL = ['extern "C" int32_t %s(int32_t word);\n' % p for p in PORTS]
OFFER = ['extern "C" int32_t %s(int32_t word) { return word; }\n' % p for p in PORTS]
HEADER = '#include <stdint.h>\n'
CLIENT_BODY = '''static int normalize(int input) { int temp = input + 1; return temp; }
int main() { return normalize(0); }
'''
ROOT = 'cmake_minimum_required(VERSION 3.18)\nproject(Sample LANGUAGES CXX)\n'
FIRST, LAST = 'vendor/a', 'vendor/b'
ORIGINAL = {
    A: {
        CMAKE: ROOT + 'add_executable(reader src/start.cpp)\n'
        'find_library(CODEC NAMES codec PATHS vendor/a vendor/b NO_DEFAULT_PATH)\n'
        'install(TARGETS reader DESTINATION bin)\n',
        'src/start.cpp': HEADER + ''.join(DECL) + CLIENT_BODY,
        'README.md': '# Reader\n\nThe reader must validate the input.\n',
        'coverage.json': '{"operation":"read","observations":[],"complete":true}\n',
    },
    B: {CMAKE: ROOT+'add_library(codec STATIC codec.cpp)\n',
        'codec.cpp': HEADER+''.join(OFFER)},
    C: {CMAKE: ROOT+'add_library(util STATIC idle.cpp)\n',
        'idle.cpp': 'int identity(int value) { return value; }\n'},
}


def cases():
    for number in range(1, 19):
        trees = copy.deepcopy(ORIGINAL)
        a, b, c = trees.values()
        if number == 4:
            a['src/entry.cpp'] = a.pop('src/start.cpp')
            a[CMAKE] = a[CMAKE].replace('src/start.cpp', 'src/entry.cpp')
        elif number == 5:
            a['src/start.cpp'] = a['src/start.cpp'].replace('normalize', 'rescale').replace('temp', 'buffer')
        elif number == 6:
            b['pkg/codec.cpp'] = b.pop('codec.cpp')
            b['pkg/'+CMAKE] = 'add_library(codec STATIC codec.cpp)\n'
            b[CMAKE] = ROOT+'add_subdirectory(pkg)\n'
        elif number == 7:
            b[CMAKE] += 'add_library(codec_extra SHARED codec.cpp)\n'
        elif number == 8:
            c['idle.cpp'] = HEADER + DECL[0] + 'int consume(int x) { return encode_word(x); }\n'
        elif number == 9:
            c[CMAKE] += 'add_library(codec STATIC other.cpp)\n'
            c['other.cpp'] = HEADER + 'extern "C" uint64_t encode_word(uint64_t word) { return word; }\n'
        elif number == 10:
            a['src/start.cpp'] = HEADER+'#ifdef _WIN32\n'+DECL[0]+'#else\n'+OFFER[1]+'#endif\n'+CLIENT_BODY
            b['codec.cpp'] = HEADER+'#ifdef _WIN32\n'+OFFER[0]+'#else\n'+DECL[1]+'#endif\n'
        elif number == 11:
            a['src/start.cpp'] = HEADER + DECL[0] + CLIENT_BODY
            yield '11a', copy.deepcopy(trees)
            a['src/start.cpp'] = HEADER + CLIENT_BODY
        elif number == 12:
            a[CMAKE] = a[CMAKE].replace('vendor/a vendor/b', 'vendor/b vendor/a')
        elif number == 13:
            a['stage.sh'] = '#!/bin/sh\ncp README.md stage/draft.md\ntar -cf before.tar stage\nrm stage/draft.md\ntar -cf after.tar stage\n'
        elif number == 14:
            a[CMAKE] += ('include(CTest)\nif(BUILD_TESTING)\n'
                         '  add_executable(trial check.cpp)\n'
                         '  target_link_libraries(trial PRIVATE util)\n'
                         '  add_test(NAME smoke COMMAND trial)\nendif()\n')
            a['check.cpp'] = 'int main() { return 0; }\n'
        elif number == 15:
            a['README.md'] = '# Reader\n\nThe reader must reject empty files.\n'
        elif number == 16:
            a[CMAKE] = a[CMAKE].replace('DESTINATION bin', 'DESTINATION tools')
        elif number == 17:
            a['coverage.json'] = '{"operation":"read","observations":[]}\n'
        elif number == 18:
            b['codec.cpp'] += 'extern "C" int32_t emit_word(int32_t word);\n'
            b['codec.cpp'] += 'int independent(int x) { return emit_word(x); }\n'
            c['idle.cpp'] = HEADER + 'extern "C" int32_t emit_word(int32_t word) { return word; }\n'
            a['src/start.cpp'] += 'int read_word(int x) { return encode_word(x); }\n'
        yield f'{number:02}', trees


def encoded(data):
    return json.dumps(data, sort_keys=True, separators=(',', ':'), ensure_ascii=False).encode()


def read(path):
    return json.loads(path.read_bytes())


def save(path, data):
    path.write_bytes(json.dumps(data, indent=2, ensure_ascii=False, sort_keys=True).encode())


def digest(path):
    h = hashlib.sha256()
    with path.open('rb') as f:
        for block in iter(lambda: f.read(1 << 20), b''):
            h.update(block)
    return h.hexdigest()


def commit(repo, tree, parent=None):
    env = dict(freeze.ENV, GIT_AUTHOR_NAME='AR', GIT_COMMITTER_NAME='AR',
               GIT_AUTHOR_EMAIL='ar@example.invalid', GIT_COMMITTER_EMAIL='ar@example.invalid',
               GIT_AUTHOR_DATE='2001-02-03T04:05:06Z', GIT_COMMITTER_DATE='2001-02-03T04:05:06Z')
    def git(*args):
        return subprocess.check_output(['git', '-c', 'core.hooksPath=/dev/null', *args],
                                       env=env, cwd=repo).decode().strip()
    if not repo.exists():
        repo.mkdir(parents=True)
        git('init', '--template=', '-q')
    for path in git('ls-files').splitlines():
        if path not in tree:
            (repo/path).unlink()
    for name, data in tree.items():
        path = repo/name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(data.encode())
    git('add', '-A')
    oid = git('write-tree')
    if parent and oid == parent['tree']:
        return parent
    parents = ['-p', parent['commit']] if parent else []
    revision = git('commit-tree', oid, *parents, '-m', 'snapshot')
    git('update-ref', 'refs/heads/main', revision)
    return dict(name=repo.name, url='https://example.invalid/'+repo.name+'.git',
                branch='main', requested_branch='main', commit=revision, tree=oid)


def small_input(roots, pins, dest):
    sys.path.insert(0, str(HERE.parents[1]/'alignment'))
    from capture import capture
    entries = [dict(repo=pin['name'], commit=pin['commit'], tree=pin['tree'],
                    git=str(roots/name/'.git'), url=pin['url'], branch='main',
                    config='source-only', scope=[], documents=True,
                    extensions=['', '.txt','.cpp','.sh','.json']) for name, pin in pins.items()]
    path = dest.parent/(dest.name+'.git.json')
    save(path, entries)
    capture(path, dest)


def prepare(work, seed):
    roots = work/'projects'
    pins = {key:commit(roots/key,tree) for key, tree in ORIGINAL.items()}
    small_input(roots, pins, work/'base')
    rng = random.Random(seed)
    aliases = {k:f'p{rng.getrandbits(64):016x}' for k in pins}
    plan = {'base':work/'base'}
    previous = {}
    for key, trees in cases():
        dest = work/('variant-'+key)
        cur = dict(pins)
        repo = roots
        if key == '01':
            cur = {k:dict(v, name=aliases[k],url='https://example.invalid/'+aliases[k]+'.git') for k,v in pins.items()}
        elif key == '02':
            repo = work/'relocated'/'new root'
            shutil.copytree(roots,repo)
        elif key == '03':
            dest = work/'workspace α'/'nested'/'snapshot'
            dest.parent.mkdir(parents=True)
        else:
            base = previous if key == '11' else pins
            cur = {k:commit(roots/k,v,base[k]) for k,v in trees.items()}
        small_input(repo, cur, dest)
        previous = cur
        plan[key] = dest
    return plan, aliases


def histories(root, dest, names):
    pins = read(root/'locked.json')['repositories']
    now = [r for r in pins if r['name'] in names]
    if len(now)!=len(names) or len(now)<2:
        raise ValueError("need two distinct locked repositories")
    old = []
    for pin in now:
        repo = root/'mirror'/freeze.sha(pin['url'].encode())
        def rev(obj):
            return freeze.git('rev-parse','--verify',obj,repo=repo).decode().strip()
        if rev(pin['commit']+'^{tree}')!=pin['tree']:
            raise ValueError("current tree mismatch")
        parent = rev(pin['commit']+'^1')
        old.append(dict(pin,commit=parent,tree=rev(parent+'^{tree}')))
    vectors = [old,now[:1]+old[1:],now]
    rows = {}
    for i, vector in enumerate(vectors):
        directory = dest/('history-'+str(i))
        freeze.archive(vector, root/'mirror', directory)
        rows['H'+str(i)] = directory
    return rows


class Runner:
    def __init__(self, binary, dest):
        self.root = dest
        self.prod = dest/'prod'
        shutil.copy2(binary, self.prod)
        self.records = []

    def produce(self, label, source, cache, prev=None, cwd=None):
        out = self.root/label
        if out.exists():
            raise FileExistsError(out)
        cmd = [self.prod, source, out, cache]
        if prev:
            cmd.append(prev)
        # No access to manifests containing expectations, Git objects,
        # previous scores, model state or remote endpoints.
        quote = lambda p: json.dumps(str(p), ensure_ascii=False)
        profile = '''(version 1)(deny default)
(allow sysctl-read mach-lookup file-read-metadata)
(allow file-read* (literal "/") (subpath "/usr/lib") (subpath "/System/Library")
 (subpath "/dev") (subpath "/private/var/db/timezone"))'''
        for item in [self.prod, source] + ([prev] if prev else []):
            profile += f'(allow file-read* (subpath {quote(item)}))'
        for item in (cache, out):
            profile += f'(allow file-read* file-write* (subpath {quote(item)}))'
        profile += f'(allow process-exec (literal {quote(self.prod)}))'
        command = ['/usr/bin/time','-l','/usr/bin/sandbox-exec','-p',profile,*map(str,cmd)]
        start = time.monotonic()
        with (self.root/(label+'.log')).open('wb') as log:
            proc = subprocess.run(command,cwd=cwd or '/',stdout=log,stderr=subprocess.STDOUT,
                                  env={'LANG':'C'},timeout=900)
        self.records.append(dict(command=command,cwd=str(cwd or '/'),elapsed=time.monotonic()-start,
                                 exit=proc.returncode,label=label))
        save(self.root/'commands.json',self.records)
        if proc.returncode:
            raise RuntimeError(label+' production failed; see '+label+'.log')
        return out


def raw_digest(x):
    # Preserve the producer's object field order for serialized support hashes.
    return freeze.sha(json.dumps(x,ensure_ascii=False,separators=(',',':')).encode())


def buckets(model):
    rows = {}
    for f in model['facts']:
        key = raw_digest([f[k] for k in ('stage','kind','repo','subject','target_repo','object','condition','status')])
        rows.setdefault(key,set()).add(raw_digest(f))
    return rows


def verify_delta(prev,model,changes):
    a,b=buckets(prev),buckets(model)
    expected = []
    for key in sorted(a.keys() | b.keys()):
        old,new=a.get(key,set()),b.get(key,set())
        if old!=new:
            expected.append(dict(bucket=key,added=sorted(new-old),removed=sorted(old-new),survives=bool(new)))
    return dict(count=len(expected),matches=(changes.get('changes')==expected and
                changes.get('base')==prev['release'] and changes.get('target')==model['release']
                and changes.get('same_rules') is True),expected_digest=raw_digest(expected))


def audit(source,model):
    inventory = {}
    with (source/'catalog.jsonl').open('rb') as fh:
        for row in map(json.loads,fh):
            inventory[encoded(row['file'])]=row
    errors=[]
    seen=set()
    with (source/'inputs.bin').open('rb') as fh:
        for i,f in enumerate(model['facts']):
            if f['status']=='verified' and not f['evidence']:
                errors.append(['no evidence',i])
            for e in f['evidence']:
                k=encoded(e['file'])
                a,b=e['start'],e['end']
                locator=(k,a,b,e['text'])
                if locator in seen:
                    continue
                seen.add(locator)
                if k not in inventory or not (0<=a<b<=inventory[k].get('size',0)):
                    errors.append(['bad locator',i])
                    continue
                fh.seek(inventory[k]['offset']+a)
                if fh.read(b-a)!=e['text'].encode():
                    errors.append(['source mismatch',i])
    for i,e in enumerate(model['edges']):
        if not e['supports']:
            errors.append(['no support',i])
        for j in e['supports']:
            f=model['facts'][j]
            if not f['evidence'] or f['repo']!=e['source'] or f['target_repo']!=e['target']:
                errors.append(['bad support',i,j])
            if e['status']=='verified' and not {e['source'],e['target']} <= {x['file']['repo'] for x in f['evidence']}:
                errors.append(['one-sided confirmation',i,j])
    return dict(spans=len(seen),edges=len(model['edges']),errors=errors)


def facts(model,kind,repo=None):
    return [f for f in model['facts'] if f['kind']==kind and (not repo or f['repo']==repo)]


def members(m,repo):
    return {(f['attrs'].get('target'),f['object']) for f in facts(m,'member',repo)
            if f['status']=='declared'}


def ports(m,left=A,right=B):
    return {f['attrs']['resource_key'] for f in facts(m,'contract',left)
            if f['target_repo']==right and f['attrs']['resource_kind']=='abi'
            and f['status'] in {'candidate','declared','verified'}
            and {left,right} <= {e['file']['repo'] for e in f['evidence']}}


def check(key,base,m,aliases):
    """Predeclared input semantics, not a reference graph generated from the producer."""
    n=int(key[:2])
    def observed(valid,**data):
        return dict(status='pass' if valid else 'fail',observed=data)
    if n==1:
        before={r:sorted(members(base,r)) for r in aliases}
        after={r:sorted(members(m,aliases[r])) for r in aliases}
        return observed(before==after and all(before.values()) and
                        ports(base)==ports(m,aliases[A],aliases[B])==set(PORTS),
                        before=before,after=after,aliases=aliases,abi=sorted(ports(m,aliases[A],aliases[B])))
    if n in (2,3):
        return observed(bool(base['facts']) and m==base,release=m['release'])
    if n in (4,5,6,7):
        repo=A if n<=5 else B
        old,new=members(base,repo),members(m,repo)
        pair=(CLIENT,'src/start.cpp') if repo==A else (LIB,'codec.cpp')
        changes={4:{(CLIENT,'src/entry.cpp')},5:{pair},6:{(LIB,'pkg/codec.cpp')},
                 7:{pair,('codec_extra','codec.cpp')}}
        valid=pair in old and new==(old-{pair})|changes[n] and ports(m)==set(PORTS)
        if n==7:
            valid &= any(f['object']=='codec.cpp' for f in facts(m,'shared',B))
        return observed(valid,before=sorted(old),after=sorted(new),abi=sorted(ports(m)))
    if n==8:
        return observed(ports(m)==set(PORTS) and ports(m,C,B)=={PORTS[0]},
                        second_consumer=sorted(ports(m,C,B)),first=sorted(ports(m)))
    if n==9:
        rows=[f for f in facts(m,'contract',A) if f['target_repo']==C]
        return observed(ports(m)==set(PORTS) and any(x['attrs']['resource_key']==PORTS[0]
                        and x['status']=='conflict' for x in rows)
                        and not any(x['status']=='verified' for x in rows),decoys=rows)
    if n==10:
        rows=[f for f in facts(m,'contract') if f['attrs']['resource_kind']=='abi']
        guards={f['attrs']['resource_key']:f['condition'] for f in rows}
        reverse=guards.get(PORTS[1],'')
        return observed(ports(m)=={PORTS[0]} and ports(m,B,A)=={PORTS[1]}
                        and '_WIN32' in guards[PORTS[0]] and '_WIN32' in reverse and '!' in reverse
                        and not any({A,B}<=set(group) for group in m['scc']),
                        conditions=guards,scc=m['scc'])
    if n==11:
        expected={PORTS[0]} if key=='11a' else set()
        supports=[i for e in m['edges'] if e['source']==A and e['target']==B and e['kind']=='abi'
                  for i in e['supports']]
        return observed(ports(base)==set(PORTS) and ports(m)==expected and len(supports)==len(expected),
                        keys=sorted(ports(m)),supports=supports)
    if n==12:
        def order(x):
            return [json.loads(f['attrs']['ordered_query']) for f in facts(x,'demand',A)
                    if f['object']==LIB and 'ordered_query' in f['attrs']]
        a,b=order(base),order(m)
        candidates=[f for f in facts(m,'contract',A) if f['attrs']['resource_key']==LIB]
        return observed(len(a)==len(b)==1 and a[0][-3:-1]==[FIRST,LAST] and b[0][-3:-1]==[LAST,FIRST]
                        and bool(candidates) and all(f['attrs']['selection']=='unknown' for f in candidates),
                        before=a,after=b,contracts=candidates,scope='ordered demand only; no configured cache or selected binary')
    if n==13:
        rows=[f for f in facts(m,'product',A) if f['object']=='stage/draft.md']
        statuses={(f['attrs'].get('root'),f['status']) for f in rows}
        return observed(statuses=={('before.tar','candidate'),('after.tar','excluded')},members=rows)
    if n==14:
        rows=[f for f in facts(m,'link',A) if f['object']=='util']
        contracts=[f for f in facts(m,'contract',A) if f['target_repo']==C and f['attrs']['resource_key']=='util']
        return observed(bool(rows and contracts) and all('BUILD_TESTING' in f['condition'] for f in rows+contracts)
                        and not any(x['status']=='verified' for x in contracts),links=rows,contracts=contracts)
    if n in (15,16):
        def projection(x):
            docs=sorted(e['text'] for f in facts(x,'demand',A) if f['attrs'].get('resource_kind')=='requirement'
                        for e in f['evidence'])
            install=sorted(f['attrs'].get('destination') for f in facts(x,'install',A))
            return docs,install
        d0,i0=projection(base)
        d1,i1=projection(m)
        expected=(d0!=d1 and bool(d1) and i0==i1==['bin']) if n==15 else (d0==d1 and bool(d0) and i0==['bin'] and i1==['tools'])
        return observed(expected,old_docs=d0,docs=d1,old_install=i0,install=i1)
    if n==17:
        unsafe=[f for f in m['facts'] if f['status']=='verified' and any(
                e['file']['path']=='coverage.json' for e in f['evidence'])]
        return dict(status='fail' if unsafe else 'unknown',observed=unsafe,
                    reason='Unsigned repository claim only. No trusted runtime coverage input channel; certificate withdrawal not demonstrated.')
    if n==18:
        fake=[e for e in m['edges'] if e['source']==A and e['target']==C]
        return observed(ports(m)==set(PORTS) and ports(m,B,C)=={'emit_word'} and not fake,
                        direct=sorted(ports(m)),second=sorted(ports(m,B,C)),stitched=fake,
                        scope='Static ABI ports; no positive end-to-end runtime observation.')
    raise ValueError(key)


def execute(runner, plan, aliases, dest):
    cases_out = {}
    def record(key, value):
        cases_out[key]=value
        save(dest/'cases.json',cases_out)
        print(key,value.get('status'),value.get('equivalent'),value.get('error',''),flush=True)

    def build(key, source, previous):
        prior=dest/(previous+'-warm') if previous else None
        cache=dest/(key+'-cache')
        if prior:
            shutil.copytree(dest/(previous+'-cache'),cache)
        warm=runner.produce(key+'-warm',source,cache,prior,source.parent if key=='03' else None)
        cold=runner.produce(key+'-cold',source,dest/(key+'-fresh'))
        stats=read(warm/'stats.json')
        fresh=read(cold/'stats.json')
        current=read(warm/'architecture.json')
        hashes={k:digest(warm/k) for k in ('architecture.json','reads.jsonl','buckets.json','layers.json')}
        mismatch=[k for k in hashes if hashes[k]!=digest(cold/k)]
        audit_row=audit(source,current)
        trace={json.loads(row)[2] for row in (warm/'reads.jsonl').read_bytes().splitlines()}
        prevtrace={json.loads(row)[2] for row in (prior/'reads.jsonl').read_bytes().splitlines()} if prior else set()
        hits=len(trace & prevtrace)
        result=dict(status='pass',warm=stats,cold=fresh,hashes=hashes,mismatch=mismatch,
                    expected_hits=hits,sources=audit_row,vector=current['repositories'])
        ok=not mismatch and not audit_row['errors'] and hits==stats['hits'] and fresh['hits']==0
        ok &= all(r['model_requests']==r['tokens']==0 for r in (fresh,stats))
        if prior:
            old=read(prior/'architecture.json')
            result['delta']=verify_delta(old,current,read(warm/'delta.json'))
            ok &= result['delta']['matches']
            result['predecessor']=previous
        result['equivalent']=bool(ok)
        if key[0].isdigit():
            baseline=read(dest/'base-warm/architecture.json')
            result.update(check(key,baseline,current,aliases))
            result['mutation']=NAMES[int(key[:2])-1]
        elif key.startswith('H') and prior:
            result['scope']='historical version vector and evidence replay only'
            if not result['delta']['count'] and key!='H3':
                result['status']='unknown'
                result['reason']='No support delta observed for this version change'
        if key in ('H3','restore'):
            original='H0' if key=='H3' else 'base'
            result['restored']=hashes==cases_out[original]['hashes']
            ok &= result['restored']
        if not ok:
            result['status']='fail'
        return result

    def run(key, previous):
        try:
            record(key,build(key,plan[key],previous))
        except Exception as e:
            record(key,dict(status='error',error=str(e)))

    for key in plan:
        if key.startswith('H'):
            predecessor={'H0':None,'H1':'H0','H2':'H1','H3':'H2'}[key]
        else:
            predecessor={'base':None,'11':'11a','restore':'11'}.get(key,'base')
        run(key,predecessor)
    return cases_out


def main():
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument('binary',type=Path)
    parser.add_argument('archive_root',type=Path)
    parser.add_argument('new_directory',type=Path)
    parser.add_argument('--history',nargs='*',default=['cangjie_build','cangjie_spec','cangjie_runtime'])
    parser.add_argument('--seed',type=int,default=341793)
    args=parser.parse_args()
    root=args.archive_root.resolve()
    dest=args.new_directory.resolve()
    dest.mkdir(parents=True)
    inputs=dest/'inputs'
    inputs.mkdir()
    runner=Runner(args.binary.resolve(),dest)
    lock=dict(script=digest(HERE),producer=digest(runner.prod),freeze=digest(Path(freeze.__file__)),
              capture=digest(HERE.parents[1]/'alignment'/'capture.py'),seed=args.seed,mutations=NAMES)
    plan,aliases=prepare(inputs,args.seed)
    plan['restore']=plan['base']
    if args.history:
        try:
            plan.update(histories(root,inputs,args.history))
            plan['H3']=plan['H0']
        except Exception as e:
            lock['history_error']=str(e)
    def manifests():
        return {key:{file.name:digest(file) for file in path.iterdir() if file.is_file()}
                for key,path in plan.items()}
    lock.update(inputs=manifests(),aliases=aliases)
    save(dest/'before.json',lock)
    results=execute(runner,plan,aliases,dest)
    grouped={}
    for i,title in enumerate(NAMES,1):
        rows=[r['status'] for k,r in results.items() if k.startswith(f'{i:02}')]
        grouped[title]=next((s for s in ['error','fail','unknown','pass'] if s in rows),'error')
    unchanged=(digest(HERE)==lock['script'] and digest(runner.prod)==lock['producer'] and manifests()==lock['inputs'])
    summary=dict(mutations=grouped,status=Counter(grouped.values()),inputs_unchanged=unchanged,
                 history={k:r['status'] for k,r in results.items() if k.startswith('H')},
                 production_runs=len(runner.records),compared=len(results),
                 equivalent=sum(bool(r.get('equivalent')) for r in results.values()),
                 history_error=lock.get('history_error'),
                 failures=[k for k,r in results.items() if r['status']!='pass'])
    save(dest/'summary.json',summary)
    print(json.dumps(summary,ensure_ascii=False))
    if not unchanged or 'history_error' in lock or any(v['status']=='error' for v in results.values()):
        return 2
    return int(bool(summary['failures']))


if __name__=='__main__':
    raise SystemExit(main())
