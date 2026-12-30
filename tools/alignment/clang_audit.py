"""Probe existing navigation targets against Clang JSON for a single translation unit.
Never import this audit as authority for a different configuration.
"""
from pathlib import Path
import hashlib,json,sys
def digest(b): return hashlib.sha256(b).hexdigest()
def walk(n):
    yield n
    for child in n.get("inner",[]): yield from walk(child)
def trees(path):
    s=path.read_text()
    dec=json.JSONDecoder()
    i=0
    while i<len(s):
        if s[i].isspace():
            i+=1
            continue
        r,i=dec.raw_decode(s,i)
        yield r
def audit(src,repo,path,dump,command):
    catalog=next(r for r in map(json.loads,(src/'input/catalog.jsonl').open()) if r['file']['repo']==repo and r['file']['path']==path)
    b=Path(path).read_bytes()
    assert digest(b)==catalog['hash']
    calls=[]
    for line in (src/'calls.json').open('rb'):
        if path.encode() not in line: continue
        data=line.strip().rstrip(b',')
        if data.startswith(b'[['):data=data[1:]
        if data.endswith(b']]'):data=data[:-1]
        f,e=json.loads(data)
        if all(f[k]==catalog['file'][k] for k in ('repo','commit','path')) and e['callee']==f:
            assert all(b[r['start']:r['end']].decode()==r['text'] for r in (e['site'],e['definition']))
            calls.append(e)
    defs={};refs={}
    for root in trees(dump):
        loc=root.get('loc',{})
        if loc.get('file')!=path or 'includedFrom' in loc:continue
        if not any(x.get('kind')=='CompoundStmt' for x in root.get('inner',[])):continue
        for key in ('id','previousDecl'):
            if key in root:defs[root[key]]=root
        for call in walk(root):
            if call.get('kind') not in ('CXXMemberCallExpr','CallExpr'):continue
            items=call.get('inner',[])
            if not items:continue
            ref=items[0]
            while ref.get('kind')=='ImplicitCastExpr': ref=ref['inner'][0]
            target=ref.get('referencedMemberDecl') or ref.get('referencedDecl',{}).get('id')
            pos=ref.get('range',{}).get('end',{}).get('offset')
            if target and pos is not None:
                refs.setdefault(pos,[]).append((target,items[1:]))
    for e in calls:
        e['audit']='unresolved'
        r=refs.get(e['site']['start'],[])
        if len(r)!=1 or r[0][0] not in defs:continue
        target,args=r[0];definition=defs[target]
        if definition['loc']['offset']!=e['definition']['start']:
            e['audit']='target_mismatch';continue
        params=[v for v in definition['inner'] if v.get('kind')=='ParmVarDecl']
        if len(params)!=len(args) or definition.get('virtual'):continue
        slots=[]
        for arg,param in zip(args,params):
            a=arg.get('range',{}).get('begin',{}).get('offset')
            last=arg.get('range',{}).get('end',{})
            if a is None or 'offset' not in last or 'tokLen' not in last:break
            end=last['offset']+last['tokLen']
            if not 0<=a<end<=len(b):break
            slots.append(dict(start=a,end=end,expr=b[a:end].decode(),formal=param.get('name'),parameter_offset=param['loc'].get('offset'),parameter_type=param['type'],argument_type=arg.get('type')))
        if len(slots)==len(params):
            e.update(audit='static_declaration_and_slots',slots=slots,signature=definition['type'],symbol=definition.get('mangledName'))
    return dict(file=catalog,command=command.read_text(),clang_ast=digest(dump.read_bytes()),calls=calls)
if __name__=='__main__':
    print(json.dumps(audit(Path(sys.argv[1]),sys.argv[2],sys.argv[3],Path(sys.argv[4]),Path(sys.argv[5])),indent=2))
