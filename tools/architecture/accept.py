"""Independent offline AR1 audit. Only reads frozen Git bytes and an immutable export.

Before the production run:
  python3 tools/architecture/accept.py sample INPUT REQUESTED_JSON REFERENCE_JSON
  python3 tools/architecture/accept.py freeze INPUT STRATA_JSON REFERENCE_JSON
After the production run:
  python3 tools/architecture/accept.py audit INPUT REFERENCE_JSON ARCHITECTURE_JSON REPORT_JSON
Do not mount the score files or the independent sample into the production process.
"""
import argparse
import bisect
import tarfile
import hashlib
import json
import re
from collections import Counter, defaultdict
from functools import lru_cache
from pathlib import Path

STAGES = tuple(f'AR{i:02d}' for i in range(1, 10))


def sha(data):
    return hashlib.sha256(data).hexdigest()


def read(path):
    return json.loads(path.read_bytes())


def save(path, data):
    # No in-place mutation of the reference, the run or an earlier audit.
    with path.open('x', encoding='utf8') as out:
        json.dump(data, out, ensure_ascii=False, indent=2)
        out.write('\n')


def vector(repos):
    return sorted((r['repo'], r['commit'], r['config']) for r in repos)


class Archive:
    def __init__(self, root, wanted=None):
        self.snapshot = read(root / 'snapshot.json')
        self.files = {}
        self.catalog_paths = set()
        self.counts = defaultdict(Counter)
        self.repos = {r['repo']: (r['commit'], r['config']) for r in self.snapshot['repositories']}
        self.blobs = (root / 'inputs.bin').open('rb')
        h = hashlib.sha256()
        with (root / 'catalog.jsonl').open('rb') as catalog:
            for raw in catalog:
                h.update(raw)
                item = json.loads(raw)
                f = item['file']
                key = f['repo'], f['path']
                if (f['commit'], f['config']) != self.repos[f['repo']]:
                    raise ValueError(('wrong catalog revision', key))
                self.counts[key[0]][item['role']] += 1
                if wanted is None:
                    self.catalog_paths.add(key)
                if 'offset' in item and (wanted is None or key in wanted):
                    if key in self.files:
                        raise ValueError(('duplicate path', key))
                    self.files[key] = item['offset'], item['size'], item['hash']
        if h.hexdigest() != self.snapshot['catalog']:
            raise ValueError('catalog digest mismatch')

    @lru_cache(maxsize=32)
    def blob(self, key):
        offset, size, digest = self.files[key]
        self.blobs.seek(offset)
        data = self.blobs.read(size)
        if len(data) != size or sha(data) != digest:
            raise ValueError(('damaged source', key))
        return data

    @lru_cache(maxsize=32)
    def newlines(self, key):
        return [m.start() for m in re.finditer(b'\n', self.blob(key))]

    def issue(self, e):
        f = e['file']
        key = f['repo'], f['path']
        if self.repos.get(key[0]) != (f['commit'], f['config']):
            return 'revision_or_config_mismatch'
        if key not in self.files:
            return 'unavailable_source'
        data = self.blob(key)
        a, b = e['start'], e['end']
        if not 0 <= a < b <= len(data):
            return 'invalid_byte_range'
        if data[a:b] != e['text'].encode():
            return 'source_mismatch'
        if e['line']==0 and data[257:262]==b'ustar':
            return
        if bisect.bisect_left(self.newlines(key),a)+1!=e['line']:
            return 'wrong_line'


def freeze(root, strata, dest):
    samples = read(strata)
    arc = Archive(root, {(r[2], r[3]) for r in samples})
    reference = []
    for idx, (stage, kind, repo, path, lines, *terms) in enumerate(samples):
        key = repo, path
        if stage not in STAGES or not terms:
            raise ValueError(('invalid reference', idx))
        data = arc.blob(key).splitlines(keepends=True)
        spans = []
        for line in ([lines] if isinstance(lines, int) else lines):
            a = sum(map(len, data[:line - 1]))
            raw = data[line - 1].rstrip(b'\r\n')
            if not raw.strip():
                raise ValueError(('empty reference', idx))
            spans.append(dict(start=a, end=a+len(raw), line=line, text=raw.decode()))
        text = '\n'.join(s['text'] for s in spans).casefold()
        if not all(t.casefold() in text for t in terms):
            raise ValueError(('reference tokens not present', idx, text, terms))
        commit, config = arc.repos[repo]
        reference.append(dict(id=f'{stage}-{idx+1}', stage=stage, kind=kind, repo=repo,
                              path=path, commit=commit, config=config, digest=arc.files[key][2],
                              spans=spans, terms=terms))
    save(dest, dict(schema='ar1-audit-1', strata_sha256=sha(strata.read_bytes()),
                    catalog=arc.snapshot['catalog'], samples=reference,
                    sampling='Purposive fixed-source strata. No extrapolation to the repository population.'))
    print(len(reference), 'frozen', sha(dest.read_bytes()))


def entries(path):
    """Read top-level object and stream facts (large LLVM exports)."""
    decoder = json.JSONDecoder()
    with path.open(encoding='utf8') as src:
        buf = ''
        pos = 0
        def fill():
            nonlocal buf, pos
            chunk = src.read(1 << 20)
            if not chunk:
                return False
            buf, pos = buf[pos:] + chunk, 0
            return True
        def peek():
            nonlocal pos
            while True:
                while pos < len(buf) and buf[pos].isspace():
                    pos += 1
                if pos < len(buf):
                    return buf[pos]
                if not fill():
                    return ''
        def expect(token):
            nonlocal pos
            if peek() != token:
                raise ValueError('expected '+token)
            pos += 1
        def take():
            nonlocal pos
            peek()
            while True:
                try:
                    v, pos = decoder.raw_decode(buf, pos)
                    return v
                except json.JSONDecodeError:
                    if not fill():
                        raise
        expect('{')
        seen = set()
        while peek() != '}':
            k = take()
            if k in seen:
                raise ValueError('duplicate key: '+k)
            seen.add(k)
            expect(':')
            if k in ('facts', 'edges'):
                expect('[')
                while peek() != ']':
                    yield k, take()
                    if peek() == ']':
                        break
                    expect(',')
                expect(']')
            else:
                yield k, take()
            if peek() == '}':
                break
            expect(',')
        expect('}')
        if peek() or not {'facts','edges','release','repositories','levels'} <= seen:
            raise ValueError('incomplete export or trailing data')


def independently_layer(names, edges):
    """Closure-based SCC equivalence and longest paths, independent of DFS order."""
    partitions = defaultdict(list)
    for e in edges:
        if e['status'] == 'verified' and 'unknown' not in e['condition']:
            partitions[e['kind'], e['condition']].append((e['source'], e['target']))
    selected = max(partitions, key=lambda k: (len(partitions[k]), k), default=None)
    reach = {n: {n} for n in names}
    for a,b in partitions.get(selected, []):
        if a in names and b in names:
            reach[a].add(b)
    for k in sorted(names):
        for n in names:
            if k in reach[n]:
                reach[n].update(reach[k])
    layers = {n: 0 for n in names}
    for n in sorted(names, key=lambda k: len(reach[k])):
        layers[n] = max((layers[m]+1 for m in reach[n] if n not in reach[m]), default=0)
    groups = {tuple(sorted(m for m in reach[n] if n in reach[m])) for n in names}
    return dict(partition=selected, levels=layers, components=sorted(groups),
                nontrivial=any(layers.values()) or any(len(c)>1 for c in groups))


def sample(root, requested, dest):
    """Freeze source-first probes without opening any production output."""
    import ast
    import warnings
    arc = Archive(root)
    names = {r['name'] for r in read(requested)['repositories']}
    buckets = defaultdict(list)
    populations = Counter()
    missing = Counter()
    providers = defaultdict(list)
    demands = []
    intent = defaultdict(list)
    build = []
    seed = 'ar1-source-sampling-v1'
    def span(data, a, b):
        return dict(start=a, end=b, line=data.count(b'\n',0,a)+1, text=data[a:b].decode())

    def capture(key, stage, kind, rule, spans, terms, **extra):
        repo, path = key
        commit, config = arc.repos[repo]
        item = dict(stage=stage,kind=kind,rule=rule,repo=repo,path=path,
                    commit=commit,config=config,digest=arc.files[key][2],spans=spans,terms=terms,**extra)
        signature = sha((seed+json.dumps(item,sort_keys=True)).encode())
        item['id'] = stage+'-'+signature[:20]
        populations[rule]+=1
        bucket=buckets[repo,rule]
        bucket.append((signature,item))
        bucket.sort(key=lambda x:x[0])
        del bucket[3:]

    def quoted(data, value, after=0):
        raw=json.dumps(value,ensure_ascii=False).encode()
        at=data.find(raw,after)
        return None if at<0 else span(data,at,at+len(raw))

    for key in arc.files:
        repo,path=key
        leaf=path.split('/')[-1].lower()
        if leaf not in ('bundle.json','readme.md','readme_zh.md','build.gn','cmakelists.txt','build.py') and not leaf.endswith('.cmake'):
            continue
        if path.count('/')>4 or arc.files[key][1] > 1_000_000:
            continue
        data=arc.blob(key)
        try:
            src=data.decode()
        except UnicodeError:
            missing['non_utf8']+=1
            continue
        if leaf=='bundle.json' and '/' not in path:
            try:
                manifest=json.loads(src)
                component=manifest['component']
                name=component['name']
                deps=component.get('deps',{}).get('components',[])
                if not isinstance(name,str) or not isinstance(deps,list):
                    raise TypeError
            except (KeyError, ValueError, TypeError, AttributeError):
                missing['unsupported_manifest']+=1
                continue
            start=data.find(b'"component"')
            ref=quoted(data,name,start)
            if not ref or not name:
                missing['unlocated_manifest']+=1
                continue
            providers[name].append((key,ref))
            capture(key,'AR02','component','manifest.component',[ref],[name])
            index=data.find(b'"components"',data.find(b'"deps"',start))
            for dep in deps:
                if not isinstance(dep,str) or index<0:
                    missing['unlocated_dependency']+=1
                    continue
                loc=quoted(data,dep,index)
                if loc:
                    demands.append((key,dep,loc))
                    capture(key,'AR04','demand','manifest.requires',[loc],[dep])
                else:
                    missing['unlocated_dependency']+=1
        if leaf.startswith('readme') and '/' not in path:
            for sentence in re.finditer(rb'(?im)^[^\r\n]{0,100}\b(?:must|shall|requires?)\b[^\r\n]{3,300}$',data):
                for token in set(re.findall(rb'\b[A-Za-z][A-Za-z0-9.+_-]{3,}\b',sentence.group())):
                    intent[repo,token.lower()].append((key,span(data,*sentence.span())))
            m=re.search(rb'(?m)^#\s+([^\r\n]+)',data)
            if m:
                title=m.group(1).decode().strip()
                capture(key,'AR01','role','document.title',[span(data,*m.span(1))],[title])
            for line in re.finditer(rb'(?im)^(?:this (?:repository|project|guide|directory)|[^\r\n]{0,30}provides? |'+
                                    '本(?:项目|仓库|指南|规范|模块)'.encode()+rb')[^\r\n]{15,500}$',data):
                tokens=re.findall(r'[A-Za-z][a-zA-Z0-9_-]{4,}|[\u4e00-\u9fff]{4,10}',line.group().decode())
                if tokens:
                    capture(key,'AR01','role','document.claim',[span(data,*line.span())],[max(tokens,key=len)])
        if leaf=='build.gn':
            for m in re.finditer(rb'(?m)^\s*(?:ohos_)?(shared_library|static_library|source_set|group|executable|prebuilt_etc|unittest|action|copy)\s*\(\s*"([\w.:-]+)"\s*\)\s*\{',data):
                capture(key,'AR02','component','gn.target',[span(data,*m.span(2))],[m.group(2).decode()])
        if leaf=='cmakelists.txt' or leaf.endswith('.cmake'):
            for m in re.finditer(rb'(?im)^[ \t]*find_package\s*\(\s*([\w.+:-]+)\s+([0-9.]+)\b', data):
                name,version=m.groups()
                build.append((key,name,span(data,*m.span())))
                for line in re.finditer(rb'(?im)^[ \t]*#[^\r\n]{0,100}\b'+re.escape(name)+rb'\s+([0-9.]+)\b[^\r\n]{0,150}$',data):
                    if line.group(1) != version:
                        capture(key,'AR08','deviation','cmake.version_comparison',
                                [span(data,*line.span()),span(data,*m.span())],
                                [name.decode(),line.group(1).decode(),version.decode()])

            for m in re.finditer(rb'(?im)^[ \t]*(add_library|add_executable|find_package|install)\s*\(\s*(?:TARGETS\s+)?([\w.+:-]+)',data):
                action=m.group(1).lower()
                if action==b'install' and not re.search(rb'(?i)\(\s*TARGETS\s+',m.group()):
                    continue
                st,kind={b'install':('AR06','product'),b'find_package':('AR04','demand')}.get(action,('AR02','component'))
                capture(key,st,kind,'cmake.'+action.decode(),[span(data,*m.span(2))],[m.group(2).decode()])
        if leaf=='build.py':
            try:
                with warnings.catch_warnings():
                    warnings.simplefilter('ignore', SyntaxWarning)
                    tree=ast.parse(src)
            except (ValueError,SyntaxError):
                missing['python_syntax']+=1
                continue
            starts=[0]+[m.end() for m in re.finditer(b'\n',data)]
            parents={c:p for p in ast.walk(tree) for c in ast.iter_child_nodes(p)}
            for call in ast.walk(tree):
                if not isinstance(call,ast.Call) or not isinstance(call.func,ast.Attribute):
                    continue
                if not isinstance(call.func.value, ast.Name):
                    continue
                fn=call.func.value.id+'.'+call.func.attr
                if fn not in ('subprocess.Popen','subprocess.run','subprocess.check_call','shutil.copy','shutil.copy2','shutil.copytree','os.remove','os.makedirs'):
                    continue
                p=parents.get(call)
                while p and not isinstance(p,(ast.FunctionDef,ast.AsyncFunctionDef,ast.Lambda)):
                    p=parents.get(p)
                if not p or not getattr(p,'name',None):
                    continue
                a=starts[p.lineno-1]+p.col_offset
                b=starts[call.lineno-1]+call.col_offset
                c=starts[call.func.end_lineno-1]+call.func.end_col_offset
                capture(key,'AR03','capability','python.local_operation',
                        [span(data,a,data.index(b'(',a)),span(data,b,c)],[p.name,fn])
    for key,name,loc in build:
        for origin,line in intent[key[0],name.lower()]:
            capture(origin,'AR08','deviation','document.requirement_comparison',[line],[name.decode()],
                    target_repo=key[0],target_path=key[1],target_span=loc)
    for key,dep,loc in demands:
        found=providers[dep]
        if len(found)==1 and found[0][0][0]!=key[0]:
            provider,target=found[0]
            capture(key,'AR05','relation','manifest.cross_declaration',[loc],[dep],
                    target_repo=provider[0],target_path=provider[1],target_span=target)
        else:
            missing['ambiguous_or_external_provider']+=1
    items=[item for b in sorted(buckets) for _,item in buckets[b]]
    save(dest,dict(schema='ar1-audit-1',catalog=arc.snapshot['catalog'],samples=items,
                   seed=seed,population=populations,unjudged=missing,requested=sorted(names),
                   unavailable=sorted(names-set(arc.repos)),extra=sorted(set(arc.repos)-names),
                   unsampled=sorted(set(arc.repos)-{i['repo'] for i in items}),
                   sampling='Bottom 3 per repository and source rule, depth <=4, file size <=1MB. '
                            'Only lexical declarations and local effects, no claim of selected provider or execution.'))
    print('sources',len(arc.repos),'samples',len(items),'eligible',populations,'unjudged',missing)


def classify(sample, fact):
    """Exact anchor and semantic tuple must agree. A lexical overlap only yields a near miss."""
    if (fact['stage'] != sample['stage'] and sample['stage']!='AR05') or fact['repo'] != sample['repo']:
        return None
    same = [e for e in fact['evidence'] if e['file']['repo']==sample['repo']
            and e['file']['path']==sample['path']]
    touched = [any(e['start'] < s['end'] and s['start'] < e['end'] for e in same)
               for s in sample['spans']]
    if not any(touched):
        return None
    if sample['kind'] == 'relation':
        if fact['target_repo'] != sample.get('target_repo',sample['terms'][0]):
            return 'target'
    elif sample.get('rule')=='manifest.requires' and fact['kind']=='part-dependency':
        if fact['object']!=sample['terms'][0]:
            return 'unresolved_semantics'
    elif sample['kind'] != fact['kind']:
        return 'kind'
    if 'target_span' in sample and not any(
            e['file']['repo']==sample['target_repo'] and e['file']['path']==sample['target_path']
            and e['start'] < sample['target_span']['end'] and sample['target_span']['start'] < e['end']
            for e in fact['evidence']):
        return 'provider_missing'
    if not all(touched):
        return 'incomplete_path'
    fields = [fact['object'], fact['subject'], fact['target_repo'], *fact['attrs'].values()]
    claim = ' '.join(re.sub(r'[a-fA-F0-9]{40,}', '',field) for field in fields).casefold()
    if not all(re.search(r'(?<![a-z0-9_])'+re.escape(term.casefold())+r'(?![a-z0-9_])',claim)
               for term in sample['terms']):
        return 'unresolved_semantics'
    if fact['status'] in ('candidate','unknown','excluded','conflict'):
        return fact['status']
    if fact['status'] not in ('verified','declared'):
        return 'unknown'
    if sample['stage'] == 'AR03' and fact['status']!='verified':
        return 'unverified_effect'
    return 'matched'


def risk(fact, repos):
    """Hard checks only. Absence of a risk here is not a semantic certificate."""
    if fact['status']!='verified':
        return []
    issues=[]
    fields=fact['attrs']
    if fact['target_repo'] and fact['target_repo']!=fact['repo']:
        if not {fact['repo'],fact['target_repo']} <= repos:
            issues.append('one_sided_verified')
    if fact['gap']:
        issues.append('open_gap_on_verified')
    if any(fields.get(k,'').casefold() in ('observed','executed','delivered','successful_run','actual_delivery')
           for k in ('level','layer','facet','status','scope')):
        if not fields.get('run') and not fields.get('inventory'):
            issues.append('no_execution_or_delivery_observation')
    if fact['kind']=='capability' and not all(fields.get(k) for k in ('entry','input','action','effects')):
        issues.append('incomplete_capability_tuple')
    return issues


def gn_check(arc,fact):
    """Check literal GN declaration and manifest operands directly in the two bound archives."""
    attrs=fact['attrs']
    ev=fact['evidence']
    gn=[e for e in ev if e['file']['path'].endswith('.gn')]
    if not gn:
        return 'false','missing_gn_block'
    repo,path=gn[0]['file']['repo'],gn[0]['file']['path']
    if {e['file']['config'] for e in ev}!={gn[0]['file']['config']}:
        return 'false','mixed_configuration'
    src=arc.blob((repo,path))
    masked=re.sub(rb'"(?:\\.|[^"\\])*"|#[^\r\n]*',lambda m:b' '*len(m[0]) if m[0].startswith(b'#') else m[0],src)
    values=[e for e in gn if re.fullmatch(r'"[\w.+-]+:[\w.+-]+"',e['text'])]
    if len(values)!=1:
        return 'unknown','nonliteral_gn_reference'
    ref=values[0]
    resource=json.loads(ref['text'])
    part,target=resource.split(':')
    if attrs.get('resource',resource)!=resource:
        return 'false','gn_resource_mismatch'
    blocks=[]
    for head in re.finditer(rb'(?m)^\s*\w+\s*\(\s*"([\w.+-]+)"\s*\)\s*\{',masked):
        if head.end()>ref['start']:
            break
        depth=1
        for delim in re.finditer(rb'"(?:\\.|[^"\\])*"|[{}]',masked[head.end():]):
            depth+=(delim[0]==b'{')-(delim[0]==b'}')
            if depth==0:
                end=head.end()+delim.start()
                if ref['end']<=end:
                    blocks.append((head[1].decode(),head.end(),end))
                break
    if len(blocks)!=1:
        return 'unknown','nonliteral_or_nested_block'
    name,lo,hi=blocks[0]
    if attrs.get('consumer_target',name)!=name:
        return 'false','gn_consumer_mismatch'
    body=masked[lo:hi]
    if not any(lo+m.start(1)<=ref['start'] and ref['end']<=lo+m.end(1)
               for m in re.finditer(rb'\bexternal_deps\s*\+?=\s*\[([^\]]*)\]',body)):
        return 'false','not_external_deps'
    owners=re.findall(rb'\bpart_name\s*=\s*"([\w.+-]+)"',body)
    if len(owners)!=1:
        return 'unknown','ambiguous_owner'
    owner=owners[0].decode()
    files={(e['file']['repo'],e['file']['path']) for e in ev if not e['file']['path'].endswith('.gn')}
    required=[]
    exported=[]
    for k in files:
        try:
            doc=json.loads(arc.blob(k))
            component=doc['component']
            dest=doc['segment']['destPath'].rstrip('/')
            if k[0]==repo and component['name']==owner:
                required.extend(component['deps']['components'])
            if component['name']==part and k[0]==attrs.get('recipient',fact['target_repo']):
                for item in component['build']['inner_kits']:
                    label=item['name'] if isinstance(item,dict) else item
                    base,_,leaf=label.partition(':')
                    if leaf==target and (base+'/').startswith('//'+dest+'/'):
                        exported.append(label)
        except (KeyError,ValueError,TypeError,AttributeError):
            return 'unknown','manifest_variant'
    if part not in required or len(exported)!=1 or attrs.get('label',exported[0])!=exported[0]:
        return 'false','missing_dependency_or_export'
    return 'true','static_gn_declaration_only'


def review_claim(arc, fact):
    """Re-parse only the scoped positive assertion, never infer execution."""
    attrs=fact['attrs']
    evidence=fact['evidence']
    if not evidence or any(arc.issue(e) for e in evidence):
        return 'false','bad_locator'
    f=evidence[0]['file']
    key=f['repo'],f['path']
    data=arc.blob(key)
    if attrs.get('resource_kind')=='gn-external' or (
            fact['kind']=='role' and any(e['file']['path'].endswith('.gn') for e in evidence)):
        return gn_check(arc,fact)
    if 'archive_sha256' in attrs:
        at=int(attrs['header_offset'])
        header=data[at:at+512]
        try:
            member=tarfile.TarInfo.frombuf(header,'utf-8','surrogateescape')
        except tarfile.HeaderError:
            return 'false','invalid_tar_header'
        body=data[at+512:at+512+member.size]
        if (at%512 or member.size!=len(body) or attrs['member_sha256']!=sha(body)
                or attrs['archive_sha256']!=arc.files[key][2] or attrs['header_bytes_hex']!=header.hex()
                or str(member.size)!=attrs['size'] or member.mode!=int(attrs['mode'],8)):
            return 'false','archive_identity_mismatch'
        if member.name.rstrip('/')!=fact['object'].rstrip('/'):
            return 'unknown','archive_name_representation'
        return 'true','archive_header_only'
    if attrs.get('scope')!='lexical-target-link-declaration' and not (
            fact['kind']=='role' and fact['object']=='资源对接'):
        return 'unknown','scope_not_adjudicated'
    if any(e['file']!=f for e in evidence):
        return 'false','different_files'
    calls=[]
    for ev in evidence:
        match=re.match(r'(?is)^\s*(add_library|target_link_libraries)\s*\(([^()]*)\)\s*$',ev['text'])
        if match:
            args=re.sub(r'(?m)#.*$','',match[2]).split()
            calls.append((ev['start'],match[1].lower(),[x.strip('"') for x in args]))
    links=[(a,args) for a,op,args in calls if op=='target_link_libraries' and args]
    offers=[(a,args) for a,op,args in calls if op=='add_library' and args]
    if len(links)!=1 or len(offers)!=1:
        return 'unknown','nonliteral_or_truncated'
    (a,link),(b,offer)=links[0],offers[0]
    name=attrs.get('resource_key',offer[0])
    if not b<a or offer[0]!=name or name not in link[1:]:
        return 'false','wrong_library_or_order'
    if name in ('PRIVATE','PUBLIC','INTERFACE','debug','optimized','general'):
        return 'false','modifier_not_operand'
    if link[0]==name:
        return 'unknown','self_link'
    return 'true','literal_link_operand_only'


def audit(root, reference, export, output):
    arc=Archive(root)
    ref=read(reference)
    if ref['catalog']!=arc.snapshot['catalog']:
        raise ValueError('sample set and archive differ')
    samples=ref['samples']
    by_source=defaultdict(set)
    for i,r in enumerate(samples):
        if arc.files[r['repo'],r['path']][2]!=r['digest']:
            raise ValueError('stale source')
        for span in r['spans']:
            if arc.issue(dict(file=r, **span)):
                raise ValueError('stale reference')
        if 'target_span' in r:
            repo=r['target_repo']
            commit,config=arc.repos[repo]
            binding=dict(repo=repo,path=r['target_path'],commit=commit,config=config)
            if arc.issue(dict(file=binding,**r['target_span'])):
                raise ValueError('stale target reference')
        by_source[r['repo'],r['path']].add(i)
    matches=[defaultdict(list) for _ in samples]
    stats={k:dict(status=Counter(), kind=Counter(), facts=0, valid=0, evidence=0,
                  valid_evidence=0, cross=0, reasons=Counter(), observations=0,
                  sample=Counter(),first_miss=Counter()) for k in STAGES}
    checked=set()
    components=defaultdict(Counter)
    trace=defaultdict(Counter)
    touched=defaultdict(set)
    issues=Counter()
    examples=defaultdict(list)
    cross={}
    edges=[]
    metadata={}
    claims=defaultdict(list)
    verified=defaultdict(Counter)
    n=0

    def issue(code, ident):
        issues[code]+=1
        if len(examples[code])<24:
            examples[code].append(ident)

    reads=export.with_name('reads.jsonl')
    if reads.exists():
        remaining=set(arc.files)
        with reads.open('rb') as rows:
            for row in rows:
                repo,path,digest,value=json.loads(row)
                key=repo,path
                if key not in remaining:
                    issue('unexpected_or_duplicate_read',key)
                    continue
                remaining.remove(key)
                if type(value)==int:
                    trace[repo]['scanned']+=1
                    trace[repo]['local_facts']+=value
                    trace[repo]['with_local_facts']+=int(value>0)
                elif value=='size-limit' and digest==arc.files[key][2]:
                    trace[repo]['size_limit']+=1
                else:
                    issue('unrecognized_read',key)
        for key in remaining:
            issue('missing_read',key)
        del remaining
    for key,x in entries(export):
        if key=='edges':
            edges.append(x)
            continue
        if key!='facts':
            if key in ('release','repositories','levels','scc','rules'):
                metadata[key]=x
            continue
        i=n
        n+=1
        stage=x['stage']
        v=stats[stage]
        v['status'][x['status']]+=1
        v['kind'][x['kind']]+=1
        v['facts']+=1
        if x['kind']=='component':
            components[x['repo']][x['status']]+=1
        if x['kind']=='unassigned':
            components[x['repo']]['unassigned_paths']+=int(x['object'])
        if x['gap']:
            v['reasons'][x['gap'][:120]]+=1
        reasons=set()
        if not x['evidence']:
            if x['kind']=='unassigned' and x['status']=='unknown':
                paths=json.loads(x['attrs']['paths'])
                if (int(x['object'])!=len(paths) or
                    (x['attrs'].get('revision'),x['attrs'].get('configuration'))!=arc.repos[x['repo']] or
                    not all((x['repo'],path) in arc.catalog_paths for path in paths)):
                    reasons.add('invalid_inventory')
            else:
                reasons.add('empty_evidence')
        if x['repo'] not in arc.repos:
            reasons.add('unbound_repository')
        linked=set()
        repos=set()
        for e in x['evidence']:
            f=e['file']
            loc=f['repo'],f['path']
            linked.update(by_source.get(loc,()))
            repos.add(f['repo'])
            v['evidence']+=1
            problem=arc.issue(e)
            if problem:
                reasons.add(problem)
            else:
                v['valid_evidence']+=1
                seen=stage,loc,e['start'],e['end']
                if seen not in checked:
                    checked.add(seen)
                    v['observations']+=1
                touched[f['repo']].add(f['path'])
        if x['evidence'] and x['repo'] not in repos:
            reasons.add('unwitnessed_origin')
        v['valid']+=int(not reasons)
        for r in reasons:
            issue(r,i)
        if x['status']=='verified':
            verified[stage][x['kind']]+=1
            verdict,reason=review_claim(arc,x)
            v.setdefault('verified_checks',Counter())[verdict]+=1
            v.setdefault('verifier_reasons',Counter())[reason]+=1
            if verdict=='false':
                issue('false_confirmation:'+reason,i)
            # Stable sample of claims per class for independent manual review.
            bucket=claims[stage,x['kind']]
            key_id=sha(json.dumps(x,sort_keys=True,ensure_ascii=False).encode())
            if len(bucket)<12 or key_id<bucket[-1][0]:
                bucket.append((key_id,i,x))
                bucket.sort(key=lambda z:z[0])
                del bucket[12:]
            for r in risk(x,repos):
                issue(r,i)
        for j in linked:
            reason=classify(samples[j],x)
            if reason:
                matches[j]['invalid_evidence' if reasons else reason].append(i)
        if x['target_repo'] and x['repo']!=x['target_repo']:
            v['cross']+=1
            cross[i]=(x['repo'],x['target_repo'],x['attrs'].get('resource_kind',x['kind']),
                      x['condition'],x['status'],not reasons,x['target_repo'] in repos)
    if sha(json.dumps([metadata['rules'],arc.snapshot['catalog']],separators=(',',':')).encode())!=metadata['release']:
        raise ValueError('release not bound to catalog and rules')
    if vector(arc.snapshot['repositories'])!=vector(metadata['repositories']):
        raise ValueError('revision or configuration mismatch')
    matrix=defaultdict(Counter)
    support_coverage=Counter()
    projected=set()
    for i,e in enumerate(edges):
        supports=e['supports']
        faults=set()
        if not supports or len(set(supports))!=len(supports):
            faults.add('empty_or_duplicate_supports')
        for j in supports:
            if j not in cross:
                faults.add('missing_support')
                continue
            a,b,k,c,status,ok,both=cross[j]
            if not ok:
                faults.add('damaged_support')
            if [a,b,k,c]!=[e['source'],e['target'],e['kind'],e['condition']]:
                faults.add('endpoint_kind_or_context_mismatch')
            if e['status']!=('unknown' if status=='verified' and not both else status):
                faults.add('status_mismatch')
            if e['status']=='verified' and (status!='verified' or not both):
                faults.add('unsupported_confirmation')
        if e['source'] not in arc.repos or e['target'] not in arc.repos:
            faults.add('open_endpoint')
        if not faults:
            projected.update(supports)
        for fault in faults:
            issue(fault,dict(edge=i))
        support_coverage['invalid' if faults else 'valid']+=1
        matrix[e['source'],e['target']][e['kind'],e['status']]+=1
    for j in cross.keys()-projected:
        issue('cross_fact_not_projected',j)
    stats['AR05']['projected_status']=Counter(e['status'] for e in edges)
    stats['AR05']['projected_valid']=support_coverage['valid']
    stats['AR05']['projected_supports']=len(projected)
    independent=independently_layer(set(arc.repos),edges)
    independent['matches_export']=(metadata['levels']==independent['levels'] and
                                   sorted(map(sorted,metadata['scc']))==list(map(list,independent['components'])))
    stats['AR07']['independent_nodes']=len(independent['levels'])
    stats['AR07']['independent_sccs']=len(independent['components'])
    stats['AR07']['verified_nontrivial']=independent['matches_export'] and independent['nontrivial']
    if not independent['matches_export']:
        issue('incorrect_layers',metadata['levels'])
    details=[]
    for r,hits in zip(samples,matches):
        stage=r['stage']
        if stage=='AR05' and 'matched' in hits:
            removed=set(hits['matched'])-projected
            if removed:
                hits['unprojected']=sorted(removed)
                hits['matched']=sorted(set(hits['matched'])-removed)
                if not hits['matched']:
                    del hits['matched']
        found='matched' in hits
        reason=next((k for k in ('matched','invalid_evidence','candidate','unknown','excluded','conflict',
                                 'unprojected','unverified_effect','unresolved_semantics','incomplete_path','provider_missing','target','kind') if k in hits),
                    'no_observation')
        v=stats[stage]
        v['sample']['total']+=1
        v['sample']['matched']+=int(found)
        if not found:
            v['first_miss'][reason]+=1
        details.append(dict(reference=r['id'],matched=found,first_miss=None if found else reason,
                            fact_ids={k:ids[:20] for k,ids in hits.items()}))
    reviews=[]
    for (stage,kind),bucket in sorted(claims.items()):
        responses=stats[stage].setdefault('precision_sample',Counter())
        for fingerprint,i,fact in bucket:
            verdict,reason=review_claim(arc,fact)
            responses[verdict]+=1
            reviews.append(dict(stage=stage,kind=kind,fingerprint=fingerprint,fact=i,
                                verdict=verdict,reason=reason,claim=fact))
    for k,v in stats.items():
        v['single']=v['facts']-v['cross']
        v['reasons']=v['reasons'].most_common(40)
        v['evidence_coverage']=v['valid_evidence']/v['evidence'] if v['evidence'] else None
        v['locator_coverage']=v['valid']/v['facts'] if v['facts'] else None
        v['sample_recall']=v['sample']['matched']/v['sample']['total'] if v['sample']['total'] else None
        counts=v.get('precision_sample',Counter())
        judged=counts['true']+counts['false']
        v['sample_precision']=counts['true']/judged if judged else None
    report=dict(release=metadata['release'],rules=metadata['rules'],verifier_sha256=sha(Path(__file__).read_bytes()), reference_sha256=sha(reference.read_bytes()),
                catalog=ref['catalog'],request_reconciliation={k:ref[k] for k in ('requested','unavailable','extra','unsampled') if k in ref},stats=stats,failures=issues,examples=examples,
                strata=details,verified_by_kind=verified,
                review=reviews,
                files={k:dict(inventory=v,evidence_files=len(touched[k]),trace=trace[k],components=components[k]) for k,v in arc.counts.items()},
                graph=dict(independent=independent,nodes=len(arc.repos),edges=len(edges),supports=support_coverage,
                           matrix=[dict(source=a,target=b,kind=k,status=s,count=n)
                                   for (a,b),counts in sorted(matrix.items()) for (k,s),n in sorted(counts.items())]),
                limits=['Precision covers judged verified outputs in bottom 12 per stage and kind. Unknowns counted separately.',
                        'Observations count distinct cited intervals, not all potential observations.',
                        'Independent source sample tests stated semantic tuples, not population recall.',
                        'Structural integrity is necessary but insufficient to establish semantic correctness.',
                        'No estimate for empty strata. AR09 requires a second run.'])
    save(output,report)
    print('audited',n,'facts and',len(edges),'edges',issues)


if __name__=='__main__':
    parser=argparse.ArgumentParser(description=__doc__)
    sub=parser.add_subparsers(dest='cmd',required=True)
    for op,keys in [('sample',('input','requested','reference')),('freeze',('input','strata','reference')),('audit',('input','reference','export','output'))]:
        p=sub.add_parser(op)
        for key in keys:
            p.add_argument(key,type=Path)
    opts=parser.parse_args()
    if opts.cmd=='sample':
        sample(opts.input,opts.requested,opts.reference)
    elif opts.cmd=='freeze':
        freeze(opts.input,opts.strata,opts.reference)
    else:
        audit(opts.input,opts.reference,opts.export,opts.output)
