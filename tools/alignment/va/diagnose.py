"""Offline VA1 failure attribution only. Never writes scores, references or production inputs.
Usage: python3 tools/alignment/va/diagnose.py RUN... [--calls frozen-calls.json]
Each RUN contains full/ and frozen c.json, d.json and e.json.
"""
import argparse
import hashlib
import json
from collections import Counter, defaultdict
from pathlib import Path

CATEGORIES = """observation_missing behavior_not_indexed retrieval_missing ranking_truncated
wrong_ast_granularity slot_unresolved definition_missing control_dependency_missing
polarity_unknown callsite_missing binding_ambiguous argument_mapping_missing
return_mapping_missing field_owner_unknown template_expansion_missing path_condition_conflict
summary_missing budget_exhausted evidence_export_missing verifier_mismatch""".split()

# Select the necessary expression within the independent compound D references.
# These are offline selectors, never inputs to retrieval or scoring.
D_ATOM = {
    'D1.5': '!Check(ctx, arrayElemTy, child.get())',
    'D2.3': 'se.indexExprs.size() != 1', 'D2.4': '!Check(ctx, i64, idxExpr)',
    'D2.5': '!Check(ctx, i64, idxExpr)', 'D3.1': 'CHIR::IntrinsicKind::VARRAY_GET ? 1U : 2U',
    'D3.2': 'sizes[i - begin]', 'D3.3': 'indexRange.IsTop()',
    'D3.4': 'ltUpperBound.IsFalse() || geLowerBound.IsFalse()',
    'D3.5': 'CreateICmpSGE(index, len)', 'D4.1': 'Is<VArrayTy>(*this)',
    'D4.2': 'Is<VArrayTy>(*this)', 'D4.3': 'Is<VArrayTy>(ty.Ty())',
    'D4.4': '!ty->IsMetCType() || ty->HasGeneric()', 'D4.5': 'Is<VArrayTy>(fb.retType->DataTy())',
}

def sha(b):
    return hashlib.sha256(b).hexdigest()

def within(a,b):
    return a['start']<=b['start'] and b['end']<=a['end']

def intersect(a,b):
    return a['start']<b['end'] and b['start']<a['end']

def file_id(f):
    return (f['repo'], f['commit'], f['path'])

def rows(path):
    with path.open('rb') as stream:
        for line in stream:
            yield json.loads(line)

def graph(path, files):
    """Read existing navigation graph, retaining unconfirmed and wrong-target sites."""
    digest=hashlib.sha256()
    calls=defaultdict(list)
    with path.open('rb') as stream:
        for raw in stream:
            digest.update(raw)
            line=raw.strip().rstrip(b',')
            if line.startswith(b'[['):line=line[1:]
            if line.endswith(b']]'):line=line[:-1]
            if not line or line==b']':
                continue
            line=line.removeprefix(b'[')
            head,sep,_=line.partition(b'},')
            if not sep:
                raise ValueError('Expected line-delimited frozen graph members')
            if b'"repo":"compiler"' not in head:
                continue
            f=json.loads(head+b'}')
            if file_id(f) in files:
                _,edge=json.loads(b'['+line)
                calls[file_id(f)].append(edge)
    return digest.hexdigest(),calls

def compile_queries(root):
    records={}
    for n in 'cde':
        for k,x in json.loads((root/f'{n}.json').read_bytes()).items():
            if x['status']=='pass':
                continue
            v=x['observed']
            if n=='c':
                e=v['expected']
                targets=[dict(t,file=e['implementation']) for t in e['nodes']]
            elif n=='d':
                e=v['code']
                targets=[dict(t,file=e['file']) for t in e['expected_spans']
                         if k not in D_ATOM or t['text']==D_ATOM[k]]
                assert targets, (k,e)
            else:
                targets=v['reference']['nodes']
            records[k]=(v,targets)
    return records

def index_points(run, files):
    out=defaultdict(list)
    with (run/'points.jsonl').open('rb') as data:
        for line in data:
            # File identity comes first in the canonical projection writer.
            head=line.partition(b',"point":')[0]
            if b'"repo":"compiler"' not in head:
                continue
            f=json.loads(head+b'}')['file']
            if file_id(f) in files:
                out[file_id(f)].append(json.loads(line))
    return out

def observed_duties(k,v,docs):
    if k=='E3.5':
        return [i for i in v['duties'] if docs[i]['duty']['modality']=='forbid']
    if not k.startswith('D'):
        return v['duties']
    doc=v['document']
    found=[]
    for i,row in docs.items():
        d=row['duty']
        if row['file']!=doc['file'] or not within(d['span'],doc['span']):
            continue
        if k in ('D3.1','D3.2','D3.3','D3.4') and d['stage']!='compile':
            continue
        if k=='D3.5' and d['stage']!='runtime':
            continue
        if k in ('D4.3','D4.4','D4.5') and d['modality']!='forbid':
            continue
        if k.startswith('D1') and d['op']!='==':
            continue
        found.append(i)
    return found

def probe(target, rows, slices):
    covered=defaultdict(list)
    for r in rows:
        p=r['point']
        for kind,nodes in [('guard',[p['guard']]),('effect',[p['effect']]),('decl',[p['decl']]),
                           ('controls',p['controls']),('operand',[o['span'] for o in p['operands']]),
                           ('source',[s['span'] for s in slices.get(r['id'],{}).get('sources',[])])]:
            if any(intersect(n,target) for n in nodes):
                covered[kind].append(r['id'])
    return dict(target=target,covered=covered)

def analyze(root, records, graph_id,calls):
    run=root/'full'
    receipt=json.loads((run/'receipt.json').read_bytes())
    assert graph_id==receipt['calls']
    assert all(v['release']==receipt['release'] for v,_ in records.values())
    files={file_id(t['file']) for _,nodes in records.values() for t in nodes}
    points=index_points(run,files)
    point={r['id']:r['point'] for group in points.values() for r in group}
    slices={r['point']:r['slice'] for r in rows(run/'slices.jsonl') if r['point'] in point}
    docs={r['id']:r for r in rows(run/'duties.jsonl')}
    duties={k:observed_duties(k,v,docs) for k,(v,_) in records.items()}
    wanted={i for group in duties.values() for i in group}
    tasks={t['duty']:t for t in rows(run/'tasks.jsonl') if t['duty'] in wanted}
    traces={t.get('read') for t in tasks.values()}
    read_refs={}
    if (run/'reads.jsonl').exists():
        for row in rows(run/'reads.jsonl'):
            if row['id'] in traces:
                data=bytes(row['bytes'])
                assert sha(data)==row['id']
                schema,entries=json.loads(data)
                assert schema=='triai-agent-read-trace/1' and len(entries)==1
                entry=entries[0]
                task=next(t for t in tasks.values() if t.get('read')==row['id'])
                response=json.dumps([task['pre'],task['cuts']],separators=(',',':'),ensure_ascii=False).encode()
                assert bytes(entry['response']).hex()==sha(response)
                assert {bytes(m['key']).hex() for m in entry['members']}=={sha(i.to_bytes(8,'little')) for i in task['pre']}
                read_refs[row['id']]=dict(schema=schema,sha256=sha(data),query=json.loads(bytes(entry['query']['arguments'])),rank_response=sha(response))
    pairs=defaultdict(dict)
    for p in rows(run/'pairs.jsonl'):
        if p['duty'] in wanted and p['point'] in point:
            assert tasks[p['duty']]['read']==p['trace']
            pairs[p['duty']][p['point']]=p
    result={}
    for k,(v,targets) in records.items():
        dids=duties[k]
        probes=[probe(t,points[file_id(t['file'])],slices) for t in targets]
        nodes=[set(i for group in pr['covered'].values() for i in group) for pr in probes]
        ids=set.union(*nodes)
        linked=[r for d in dids for i,r in pairs[d].items() if i in ids]
        edges=[]
        if k.startswith('E'):
            for a,b,kind in v['reference']['required']:
                if '|' not in kind:
                    continue
                x,y=targets[a],targets[b]
                found=[r for r in calls[file_id(x['file'])] if intersect(r['site'],x)]
                # Imported navigation edges never establish a trusted S02 binding.
                bound=[r for r in found if not r['id'].startswith('navigation:') and r['confirmed'] and file_id(r['callee'])==file_id(y['file']) and intersect(r['definition'],y)]
                edges.append(dict(start=a,end=b,kind=kind,sites=found,bound=[r['id'] for r in bound]))
        category,why=classify(k,v,dids,nodes,probes,linked,edges,point,slices,tasks)
        assert category in CATEGORIES
        layer={'evidence_export_missing':'export','verifier_mismatch':'verification'}.get(category,'production')
        result[k]=dict(first_failure=category,layer=layer,why=why,duties=dids,targets=probes,graph=edges,
                       point_evidence={i:dict(guard=point[i]['guard'],effect=point[i]['effect'],decl=point[i]['decl'],truth=point[i]['truth'],
                            slice_exported=i in slices,calls=slices.get(i,{}).get('calls',[])) for i in sorted(ids)},
                       observations={d:dict(key=docs[d].get('key'),span=docs[d]['duty']['span'],action=docs[d]['duty']['action'],stage=docs[d]['duty']['stage']) for d in dids},
                       related_pairs=linked,source='full/points.jsonl, full/slices.jsonl, full/pairs.jsonl, full/tasks.jsonl',
                       gate=f'{k[0].lower()}.json#{k}')
    assert len(result)==len(records)
    rep=dict(category_counts={c:sum(r['first_failure']==c for r in result.values()) for c in CATEGORIES},release=receipt['release'],rules=receipt['rules'],graph_sha256=graph_id,
             counts=Counter(r['first_failure'] for r in result.values()),
             layers=Counter(r['layer'] for r in result.values()),
             reads={d:dict(trace=t.get('read'),archive=read_refs.get(t.get('read'),'not exported'),
                           state=t['state'],cuts=t.get('cuts'),visited=t.get('visited'),
                           pre=t.get('pre'),retained=t.get('retained')) for d,t in tasks.items()},
             failures=result)
    (root/'diagnosis.json').write_text(json.dumps(rep,ensure_ascii=False,indent=2)+'\n')
    print(root.name,rep['counts'])
    for k,r in result.items():
        print(k,r['first_failure'],r['duties'],[list(t['covered']) for t in r['targets']],
              [(e['start'],len(e['sites']),len(e['bound']))for e in r['graph']])

def classify(k,v,dids,nodes,probes,linked,edges,points,slices,tasks):
    if not dids:
        return 'observation_missing','未找到适用于该断言的规范义务'
    if any(d not in tasks for d in dids):
        return 'evidence_export_missing','义务已导出但未找到对应检索任务'
    if k.startswith('E'):
        for edge in edges:
            if not edge['sites']:
                return 'callsite_missing',f"已有图中源端 {edge['start']} 无对应调用点"
            if not edge['bound']:
                return 'binding_ambiguous',f"已有图中源端 {edge['start']} 没有确证到目标 {edge['end']} 的调用"
    if any(not group for group in nodes):
        i=next(i for i,g in enumerate(nodes) if not g)
        return 'behavior_not_indexed',f'端点 {i} 缺少重叠判断、操作数及已导出的切片来源'
    if k.startswith('E'):
        if edges:
            if any('return|' in e['kind'] for e in edges):
                return 'return_mapping_missing','已有调用图已定位，缺少可复核返回槽映射'
            return 'argument_mapping_missing','已有图定位后，导出未证明实参与目标形参的对应'
        if k=='E3.5':
            if any(not any(r['point'] in group for r in linked) for group in nodes):
                return 'retrieval_missing','禁止返回义务未召回全部诊断入口，参数许可义务不参与该项核对'
        elif k in ('E1.1','E1.2','E1.4','E3.4'):
            return 'field_owner_unknown','端点重叠，但未找到验证对象身份的完整字段流'
        elif k=='E3.2':
            return 'control_dependency_missing','存在候选判断，但不能串接入口和两层条件'
        return 'summary_missing','未导出同一义务下完整确证路径'
    if k.startswith('C') and len(nodes)>1:
        # The C gate requires the connected predicate and effect of one point.
        common=set.intersection(*(set(i for name in ('guard','effect','controls') for i in t['covered'].get(name,[])) for t in probes))
        if not common:
            return 'wrong_ast_granularity','目标条件与出口散落在不同节点，缺少同一判断点下的可验证组合'
        linked=[r for r in linked if r['point'] in common]
    viable=linked
    if k.startswith('D'):
        viable=[p for p in linked if p['point'] in set(probes[0]['covered'].get('guard',[])+probes[0]['covered'].get('effect',[])+probes[0]['covered'].get('source',[]))]
        if not viable and not any(probes[0]['covered'].get(t) for t in ('guard','effect','source')):
            return 'wrong_ast_granularity','仅见附属字段或外围条件，没有独立判断或切片源'
    if k=='D3.4':
        viable=[r for r in viable if points[r['point']]['guard']['text']=='ltUpperBound.IsFalse()']
    if not viable:
        return 'retrieval_missing','源端有索引，但无对应义务与目标判断点的配对。通道截断本身不能证明目标被截断'
    if not any(1<=p['pair']['rank']<=20 for p in viable):
        return 'ranking_truncated','已进入排序池，未进入最终前二十'
    if not any(p['anchor'] for p in viable):
        return 'slot_unresolved','存在候选判断点，但没有绑定该主体及动作的已核实位置'
    if k.startswith('C'):
        if any(r.get('missing') for r in v['differences']):
            return 'wrong_ast_granularity','已出现位置锚点，但未覆盖完整语法节点'
        return 'slot_unresolved','已存在位置候选，义务与判断点证据仍不一致'
    if k=='D1.5' or k=='D4.5':
        return 'control_dependency_missing','未分离其他失败分支或前置排除条件'
    return 'slot_unresolved','候选缺少所需操作数角色、来源或绑定'

if __name__=='__main__':
    ap=argparse.ArgumentParser(description=__doc__)
    ap.add_argument('roots',nargs='+',type=Path)
    ap.add_argument('--calls',type=Path)
    args=ap.parse_args()
    runs=[(p,compile_queries(p)) for p in args.roots]
    files={file_id(t['file']) for _,records in runs for _,nodes in records.values() for t in nodes}
    sha_id,edges=graph(args.calls or args.roots[0].resolve().parents[1]/'calls.json',files)
    for p,records in runs:
        analyze(p,records,sha_id,edges)
