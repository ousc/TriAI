#!/usr/bin/env python3
"""Public, source-pinned development regression. Never imported by production.
freeze takes only the repository manifest. score needs no checkout or network.
"""
import argparse
import hashlib
import json
from pathlib import Path
import re
import shutil
import subprocess
from functools import lru_cache

SPEC = '28194b6c7fc9c1a33d6e5ed390ce2d21b4e0f88dd2ce2cc816c111b56dbeb5d1'
PINS = dict(app='8316ab3bba95b282145d8611dd80c2ec501e0642',
            compiler='0d0f7fa59525ec82ab6860d2a4849dc3f9bded58',
            runtime='24bce53d05baa271b13841f29bbe78ad8d10d9dc',
            llvm='ae03e0a336cefda6ad030d499e106e01a05126ef')
TY = 'docs/Chapter_02_Types.md'
CABI = 'docs/Chapter_13_Interop.md'
AST = 'src/AST/Types.cpp'
TYPES = 'src/Sema/TypeCheckType.cpp'
EXPR = 'src/Sema/TypeCheckBuiltinExpr.cpp'
TC = 'src/Sema/TypeChecker.cpp'
SUB = 'src/Sema/TypeCheckExpr/SubscriptExpr.cpp'
GEN = 'src/CodeGen/CJNative/CJNativeIntrinsicsCall.cpp'
DISPATCH = 'src/CodeGen/Base/IntrinsicsDispatcher.cpp'
INTEROP = 'src/Sema/FFI/CFFICheck.cpp'
# Query clause, implementation predicate and consequence, unambiguous operand
# anchors at the predicate (not arbitrary words from the surrounding function).
POS = [
 ('literal-token',TY,2099,'Int64','src/Parse/ParseType.cpp',56,101,102,'!Seeing','parse_expect_integer_literal_varray',['TokenKind::INTEGER_LITERAL'],'parse'),
 ('literal-range',TY,2099,'Int64','src/Sema/PreCheck.cpp',605,616,617,'IsOutOfRange','sema_exceed_num_value_range',['le->constNumValue.asInt'],'type'),
 ('literal-size',TY,2099,'一致',EXPR,311,346,347,'!=','sema_varray_size_match',['vt->size','al.children.size()'],'type'),
 ('type-identity',TY,2081,'不同',AST,1281,1284,1284,'typeArgs ==','size ==',['typeArgs','q->typeArgs','size','q->size'],'type'),
 ('subscript-type',TY,2143,'Int64',SUB,154,165,169,'!Check','ReportDiag',['i64','idxExpr'],'type'),
 ('compile-bounds',TY,2066,'编译报错','src/CHIR/Optimization/RangePropagation.cpp',238,258,260,'ltUpperBound.IsFalse','chir_idx_out_of_bounds',['ltUpperBound'],'analysis'),
 ('generated-bounds',TY,2066,'抛出异常',GEN,198,204,212,'CreateICmpSGE','CreateOutOfBoundException',['index','len'],'generation'),
 ('write-check',TY,2066,'索引',DISPATCH,337,349,350,'needIdxCheck','CallVArrayIntrinsicIndexCheck',['needIdxCheck'],'generation'),
 ('read-check',TY,2066,'索引',DISPATCH,337,356,362,'VARRAY_GET','CallVArrayIntrinsicIndexCheck',['VARRAY_GET'],'generation'),
 ('array-ctype',CABI,577,'CType',AST,989,993,993,'!typeArgs[0]->IsUnit','IsMetCType',['typeArgs[0]'],'type'),
 ('cfunc-unit',CABI,388,'Unit',AST,989,998,998,'!param->IsUnit','IsMetCType',['param'],'type'),
 ('return-signature',CABI,592,'返回类型',TYPES,370,382,383,'Is<VArrayTy>','sema_varray_in_cfunc',['ty.Ty()'],'type'),
 ('return-body',CABI,592,'返回类型',INTEROP,533,565,568,'Is<VArrayTy>','sema_varray_in_cfunc',['fb.retType->DataTy()'],'type'),
 ('param-array',CABI,598,'inout',TC,583,600,601,'argTy && varrParamTy','realTarget = target',['argTy','varrParamTy'],'type'),
 ('param-pointer',CABI,604,'inout',TC,583,598,599,'argTy && ptrParamTy','GetVArrayTy',['argTy','ptrParamTy'],'type'),
 ('modify-arg',CABI,598,'inout',TC,583,613,614,'!ChkInoutFuncArg','GetInvalidTy',['fa'],'type'),
 ('ctype-arg',CABI,598,'inout',TC,583,617,618,'!exprTy.Ty()->IsMetCType','DiagnoseNonCTypeInout',['exprTy'],'type'),
]
NEG = [
 ('reference-restriction-is-not-length',TY,2099,'compiler',TYPES,152,155,'isReferenceType'),
 ('element-check-is-not-length',TY,2099,'compiler',EXPR,354,356,'arrayElemTy'),
 ('other-array-identity',TY,2081,'compiler',AST,1275,1279,'ArrayTy::operator=='),
 ('index-arity-is-not-type',TY,2143,'compiler',SUB,157,159,'sema_varray_subscript_num'),
 ('same-spelling-other-signature',TY,2099,'compiler','src/Sema/ConstEvaluationChecker.cpp',692,696,'ChkArrayLit'),
 ('formatting-is-not-parsing',TY,509,'runtime','stdlib/libs/std/core/to_string.cj',206,213,'toString'),
 ('unrelated-array',TY,2081,'compiler',AST,446,454,'CORE_PACKAGE_NAME'),
]
# These are distinct partial witnesses. Do not grade a declaration, a build
# hypothesis or an unexplained residual as a complete predicate.
EXTRA = [
 ('length-factory','compiler','src/Sema/TypeManager.cpp',238,240,'GetTypeTy<VArrayTy>'),
 ('length-storage','compiler','include/cangjie/AST/Types.h',657,663,'size(size)'),
 ('element-collection','compiler','src/Parse/ParseAtom.cpp',402,415,'children.emplace_back'),
 ('separate-commas','compiler','include/cangjie/AST/Node.h',2794,2803,'commaPosVector'),
 ('literal-dispatch','compiler',TC,1279,1281,'ChkArrayLit'),
 ('reference-filter','compiler',TYPES,103,136,'IsCFunc'),
 ('recursive-projection','compiler',TYPES,138,157,'isReferenceType'),
 ('primitive-set','compiler',AST,969,976,'TYPE_UNIT'),
 ('mutability','compiler',TC,632,650,'sema_inout_must_be_var_variable'),
 ('pointer-write','compiler',TC,627,629,'GetPointerTy'),
 ('dimension','compiler',GEN,496,507,'getNumElements'),
 ('exception-construction','compiler',GEN,849,854,'CreateExceptionAndThrow'),
 ('exception-init','compiler',GEN,827,839,'CallExceptionIntrinsicThrow'),
 ('exception-throw','compiler','src/CodeGen/IRBuilder.cpp',546,560,'CreateInvoke'),
 ('exception-intrinsic','compiler',GEN,71,75,'cj_throw_exception'),
 ('stdlib-exception','runtime','stdlib/libs/std/core/index_out_of_bounds_exception.cj',11,13,'class IndexOutOfBoundsException'),
 ('darwin-alias','runtime','runtime/src/MacAlias.h',96,97,'CJ_MCC_ThrowException'),
 ('common-alias','runtime','runtime/src/CommonAlias.h',75,75,'CJ_MCC_ThrowException'),
 ('runtime-throw','runtime','runtime/src/CompilerCalls.cpp',587,587,'ExceptionManager::ThrowException'),
 ('value-entry','runtime','stdlib/libs/std/math/math_extension.cj',82,89,'Int64.Max'),
]

def save(path,data,immutable=False):
    encoded=(json.dumps(data,ensure_ascii=False,sort_keys=True,indent=2)+'\n').encode()
    if immutable and path.exists():
        if path.read_bytes()!=encoded:
            raise ValueError(f"refusing to change frozen inputs in {path}")
    else:
        path.write_bytes(encoded)
    return hashlib.sha256(encoded).hexdigest()

def freeze(manifest,out):
    repos={row['repo']:row for row in json.loads(manifest.read_text())}
    if {name:r['commit'] for name,r in repos.items()}!=PINS:
        raise ValueError('unexpected pins for the public reference')
    @lru_cache(None)
    def read(repo,path):
        return subprocess.check_output(['git','--git-dir='+repos[repo]['git'],'show',PINS[repo]+':'+path])
    def locate(repo,path,low,high,needle):
        raw=read(repo,path)
        lines=raw.splitlines(keepends=True)
        start=sum(map(len,lines[:low-1]))
        excerpt=b''.join(lines[low-1:high]).rstrip(b'\r\n')
        if needle.encode() not in excerpt:
            raise ValueError((path,low,needle))
        return dict(repo=repo,commit=PINS[repo],path=path,line=low,end_line=high,start=start,
                    end=start+len(excerpt),text=excerpt.decode(),sha256=hashlib.sha256(raw).hexdigest())
    positives=[]
    for name,path,line,word,src,decl,guard,effect,test,result,slots,stage in POS:
        positives.append(dict(name=name,source=locate('app',path,line,line,word),stage=stage,
            decl=locate('compiler',src,decl,decl,''),guard=locate('compiler',src,guard,guard,test),
            effect=locate('compiler',src,effect,effect,result),slots=slots))
    negatives=[dict(name=n,source=locate('app',p,l,l,''),target=locate(r,f,a,b,t)) for n,p,l,r,f,a,b,t in NEG]
    context=[dict(name=n,target=locate(r,f,a,b,t)) for n,r,f,a,b,t in EXTRA]
    print('frozen',save(out,dict(spec=SPEC,pins=PINS,positives=positives,negatives=negatives,context=context),True))

def probes(out):
    """Standalone differential observations. Installed SDK is not the source pin."""
    out.mkdir(parents=True,exist_ok=True)
    compiler=Path(shutil.which('cjc') or 'cjc').resolve(strict=True)
    version=subprocess.check_output([compiler,'--version'],text=True).strip()
    data=dict(compiler=str(compiler),sha256=hashlib.sha256(compiler.read_bytes()).hexdigest(),version=version,
              source_revision_verified=False,observations=[])
    cases={f'length_{n}_{m}':f'let x: VArray<Int64, ${n}> = ['+','.join(['1']*m)+']'
           for n,m in [(0,0),(0,1),(1,0),(1,1),(2,2)]}
    init='let x: VArray<Int64, $1> = [1]\n'
    cases.update(dict(
        tail_comma='let x: VArray<Int64, $1> = [1,]',
        bad_element='let x: VArray<Int64, $1> = [true]',
        size_negative='let x: VArray<Int64, $-1> = []',
        size_overflow='let x: VArray<Int64, $9223372036854775808> = []',
        type_change=init+'let y: VArray<Bool, $1> = x',
        value_change=init+'let y: VArray<Int64, $2> = x',
        subscript_ok=init+'println(x[0])',
        subscript_type=init+'let j: Int32 = 0\nprintln(x[j])',
        subscript_arity=init+'println(x[0,0])',
        static_read=init+'println(x[1])',
        static_write=init.replace('let ','var ')+'x[1] = 3',
        ))
    cases={k:'main() {\n'+v+'\n}\n' for k,v in cases.items()}
    for name,sig in [('unit_return','() -> Unit'),('unit_pointer','(CPointer<Unit>) -> Unit'),
                     ('unit_array','(VArray<Unit, $1>) -> Unit'),('array_arg','(VArray<Int64, $1>) -> Unit'),
                     ('array_return','() -> VArray<Int64, $1>')]:
        cases[name]='func accept(f: CFunc<'+sig+'>): Unit {}\nmain() {}\n'
    cases['foreign_return']='foreign func give(): VArray<Int64, $1>\nmain() {}\n'
    for name,ty,binding in [('inout_array','VArray<Int64, $1>','var'),('inout_pointer','CPointer<Int64>','var'),
                          ('immutable','VArray<Int64, $1>','let')]:
        cases[name]='func accept(f: CFunc<('+ty+') -> Unit>): Unit {\n'+init.replace('let ',binding+' ')+'unsafe { f(inout x) }\n}\nmain() {}\n'
    for suffix,body in [('read','return x[i]'),('write','x[i] = 9\n    return x[0]')]:
        cases['dynamic_'+suffix]=("""func access(i: Int64): Int64 {
    var x: VArray<Int64, $1> = [7]
    %s
}
main() {
    try {
        println(access(0))
        println(access(1))
    } catch (_: IndexOutOfBoundsException) {
        println("caught bounds")
    }
}
""" % body)
    for name,source in cases.items():
        path=out/(name+'.cj')
        path.write_text(source)
        cmd=[str(compiler),path.name,'-o',name,'--diagnostic-format=json']
        res=subprocess.run(cmd,cwd=out,stdout=subprocess.PIPE,stderr=subprocess.STDOUT,timeout=90)
        (out/(name+'.log')).write_bytes(res.stdout)
        try:
            parsed=json.loads(res.stdout or b'{"Diags":[]}')
            errors=[diag['DiagKind'] for diag in parsed['Diags'] if diag['Severity']=='error']
        except (ValueError,KeyError):
            errors=None
        data['observations'].append(dict(name=name,source=source,command=cmd,code=res.returncode,errors=errors))
        if name.startswith("dynamic_") and res.returncode==0:
            run=subprocess.run([str((out/name).resolve())],cwd=out,stdout=subprocess.PIPE,stderr=subprocess.STDOUT,timeout=10)
            data['observations'][-1].update(runtime_code=run.returncode,runtime_stdout=run.stdout.decode(errors='replace'))
        print(name,res.returncode,errors,flush=True)
        save(out/'observations.json',data)

STAGES=('lexical','typed','slice','calls','reverse')
LEVELS=('function','branch','operand_expressions','mapped_slots','direction','stage','consequence','local_support','complete')
GOLD_HASH='79f8077d0ee3b004c6aa6694147c4e8ce97a24d2cdcaf36293df79a48befc699'

def rows(path,required_paths=None):
    # The full point export can be several GiB. All development paths are ASCII.
    markers=tuple(json.dumps(x).encode() for x in required_paths or ())
    with path.open('rb') as stream:
        for raw in stream:
            if not markers or any(m in raw for m in markers):
                yield json.loads(raw)

def overlaps(span,ref):
    """Require the actual pinned byte range, not a guessed method name."""
    return span['start']<ref['end'] and ref['start']<span['end']

def same(file,ref):
    return all(file[k]==ref[k] for k in ('repo','commit','path'))

def matches(slot,operand):
    # An unqualified size cannot stand in for q->size or another receiver.
    text=re.sub(r'\s+','',operand['span']['text'])
    if text==slot:
        return True
    # Preserve casts in the production evidence and require the exact inner operand.
    return bool(re.fullmatch(r'(?:static_cast|dynamic_cast)<[^()]+>\('+re.escape(slot)+r'\)',text))

def correspond(slots,operands,indices):
    def assign(rest,remaining):
        if not rest:
            return True
        return any(matches(rest[0],operands[i]) and assign(rest[1:],remaining-{i})
                   for i in sorted(remaining))
    return assign(slots,set(indices))

def exact_site(ref,p):
    # Guard ranges can have many atoms on one line. Require the distinctive
    # predicate marker; neighbouring roles and comments earn no branch credit.
    marker=next(r[8] for r in POS if r[0]==ref['name'])
    return overlaps(p['guard'],ref['guard']) and marker in p['guard']['text']

def grade(ref,p,d,pair):
    exact_decl=overlaps(p['decl'],ref['decl'])
    branch=exact_decl and exact_site(ref,p)
    operands=p['operands']
    mapped=[j for i,j in pair['mapping'] if 0<=i<len(d['roles']) and 0<=j<len(operands)]
    expression=branch and correspond(ref['slots'],operands,range(len(operands)))
    mapping=(expression and len(set(mapped))==len(mapped) and
             len({i for i,j in pair['mapping']})==len(mapped) and
             correspond(ref['slots'],operands,mapped) and
             'ambiguous_operand_mapping' not in pair['gaps'])
    if mapping and ref['name']=='literal-size':
        expected={'declared':'vt->size','actual':'al.children.size()'}
        mapping=all(any(d['roles'][i]['kind']==kind and matches(slot,operands[j])
                        for i,j in pair['mapping']) for kind,slot in expected.items())
    # All reference tests are expressed in their original orientation. A
    # boolean-return predicate is the expression itself, not its caller's polarity.
    direction=branch and p['truth'] is True
    stage=branch and p['stage']=={'type':'typecheck'}.get(ref['stage'],ref['stage'])
    result=next(r[9] for r in POS if r[0]==ref['name'])
    effect=branch and overlaps(p['effect'],ref['effect']) and result in p['effect']['text']
    support=branch and mapping and direction and stage and effect and pair['status']=='local_support' and not pair['gaps']
    # A local witness, even if all slots match, is not proof for every entrance.
    complete=all((support,mapping,direction,stage,effect)) and not pair['gaps'] and not p['unknown'] and not d['unknown'] and pair.get('all_paths_proven') is True
    return dict(zip(LEVELS,[exact_decl,branch,expression,mapping,direction,stage,effect,support,complete]))

def measure(ranks,refs):
    ids={ref['name'] for ref in refs}
    groups={(ref['source']['path'],ref['source']['line']) for ref in refs}
    by_k={}
    for k in (1,3,5,10,20):
        hit={name for name in ids if 1<=ranks.get(name,0)<=k}
        queries={(r['source']['path'],r['source']['line']) for r in refs if r['name'] in hit}
        by_k[k]=dict(hit=len(queries),queries=len(groups),hit_rate=len(queries)/len(groups) if groups else None,
                     pairs=len(hit),targets=len(ids),recall=len(hit)/len(ids) if ids else None)
    return by_k

def score(gold,run,out):
    digest=hashlib.sha256(gold.read_bytes()).hexdigest()
    if digest!=GOLD_HASH:
        raise ValueError('public reference hash mismatch')
    data=json.loads(gold.read_text())
    refs=data['positives']
    neg=data['negatives']
    wanted={(r['source']['path'],r['source']['line']) for r in refs+neg}
    sources={}
    source_paths={}
    for row in rows(run/'duties.jsonl'):
        file=row['file']
        if file['commit']!=PINS[file['repo']]:
            raise ValueError('unexpected source revision')
        if file['repo']!='app':
            continue
        span=row['duty']['span']
        for path,line in wanted:
            if path==file['path'] and span['line']<=line<=span['line']+span['text'].count('\n'):
                sources[row['id']]=row['duty']
                source_paths[row['id']]=path
                break
    pairs={}
    for row in rows(run/'pairs.jsonl'):
        if row['duty'] in sources:
            pairs.setdefault(row['point'],[]).append(row)
    outputs={r['name']:dict(name=r['name'],source_duties=[i for i,d in sources.items() if source_paths[i]==r['source']['path'] and overlaps(d['span'],r['source'])],indexed=False,witnesses=[]) for r in refs}
    denied={r['name']:dict(retrieved=[],false_confirmations=[]) for r in neg}
    ranks={s:{level:{} for level in LEVELS} for s in STAGES}
    residual={r['name']:[] for r in data['context']}
    relevant_paths={r['guard']['path'] for r in refs}|{r['target']['path'] for r in neg+data['context']}
    for row in rows(run/'points.jsonl',relevant_paths):
        p,file,point=row['point'],row['file'],row['id']
        if file['path'] not in relevant_paths:
            continue
        if file['commit']!=PINS[file['repo']]:
            raise ValueError('unexpected code revision')
        for r in data['context']:
            if same(file,r['target']) and any(overlaps(p[key],r['target']) for key in ('guard','effect')):
                residual[r['name']].append(point)
        for r in refs:
            if not same(file,r['guard']) or not overlaps(p['decl'],r['decl']):
                continue
            name=r['name']
            rec=outputs[name]
            if exact_site(r,p):
                rec['indexed']=True
            for item in pairs.get(point,[]):
                duty=item['duty']
                if duty not in rec['source_duties']:
                    continue
                pair=item['pair']
                levels=grade(r,p,sources[duty],pair)
                witness=dict(duty=duty,point=point,status=pair['status'],rank=item['stages'],levels=levels,
                             guard=p['guard']['line'],effect=p['effect']['line'],gaps=pair['gaps'],mapping=pair['mapping'])
                rec['witnesses'].append(witness)
                for stage,by_level in ranks.items():
                    n=item['stages'].get(stage)
                    if n:
                        for key,ok in levels.items():
                            if ok:
                                by_level[key][name]=min(n,by_level[key].get(name,n))
        for r in neg:
            if not same(file,r['target']) or not any(overlaps(p[key],r['target']) for key in ('guard','effect')):
                continue
            for item in pairs.get(point,[]):
                duty=item['duty']
                if source_paths[duty]==r['source']['path'] and overlaps(sources[duty]['span'],r['source']):
                    rec=denied[r['name']]
                    rec['retrieved'].append([duty,point])
                    if item['pair']['status'] in ('local_support','verified','confirmed','complete'):
                        rec['false_confirmations'].append([duty,point])
    ablations={}
    prev=set()
    for stage,by_level in ranks.items():
        hit={name for name,k in by_level['branch'].items() if k<=20}
        ablations[stage]=dict(metrics={level:measure(rs,refs) for level,rs in by_level.items()},
                              ranks=by_level,gained=sorted(hit-prev),lost=sorted(prev-hit))
        prev=hit
    for name,rec in outputs.items():
        rec['lowest_unmet']=next((level for level in LEVELS if ranks['reverse'][level].get(name,21)>20),None)
        if not rec['source_duties']:
            rec['lowest_unmet']='no_duty'
        elif not rec['indexed']:
            rec['lowest_unmet']='point_missing'
    summary=dict(hash=digest,kind='public development anchors; not blind recall',queries='source lines, union over extracted obligations',
                 targets=len(refs),indexed=sum(r['indexed'] for r in outputs.values()),
                 negatives=len(neg),negative_hits=sum(bool(r['retrieved']) for r in denied.values()),
                 negative_false_confirmations=sum(bool(r['false_confirmations']) for r in denied.values()),
                 top20={s:{k:v[20]['pairs'] for k,v in a['metrics'].items()} for s,a in ablations.items()})
    summary.update(complete_gate='Requires explicit all_paths_proven; no such proof from local evidence',
                   mapping_gate='Distinct mapped expression slots; literal-size additionally checks declared/actual orientation',
                   direction_gate='Pinned predicate syntax and true branch; no claim about caller interpretation',
                   reference_type='Frozen public development set. Multiple obligations on a line contribute union recall only.')
    print(json.dumps(summary,ensure_ascii=False))
    save(out,dict(summary=summary,ablations=ablations,results=outputs,negatives=denied,context_points=residual))

if __name__=='__main__':
    parser=argparse.ArgumentParser(description=__doc__)
    sub=parser.add_subparsers(dest='action',required=True)
    for action,params in [('freeze',('manifest','output')),('probes',('output',)),('score',('gold','run','output'))]:
        cmd=sub.add_parser(action)
        for key in params:
            cmd.add_argument(key,type=Path)
    args=parser.parse_args()
    if args.action=='freeze':
        freeze(args.manifest,args.output)
    elif args.action=='probes':
        probes(args.output)
    else:
        score(args.gold,args.run,args.output)
