"""Expand finite relational rules to Lean definitions and checked theorems.
Run from lean/. The generated .lean files are the proof artifacts.
The model specification itself must be reviewed, independent of Lean checking."""
import ast, html, json, re
from pathlib import Path
base,meta,sig={}, {}, {}
prev='E2ECore'
def emit(t,b):
    if isinstance(t,ast.Name):return t.id
    if isinstance(t,ast.Constant):return str(t.value)
    if isinstance(t,ast.BoolOp):
        op=(' && ' if b else ' ∧ ') if isinstance(t.op,ast.And) else (' || ' if b else ' ∨ ')
        return '('+op.join(emit(v,b) for v in t.values)+')'
    if isinstance(t,ast.UnaryOp):return ('(!' if b else '(¬ ')+emit(t.operand,b)+')'
    if isinstance(t,ast.Compare):
        op={ast.Eq:' = ',ast.Lt:' < ',ast.LtE:' ≤ '}[type(t.ops[0])]
        return ('(decide (' if b else '(')+emit(t.left,b)+op+emit(t.comparators[0],b)+('))' if b else ')')
    if isinstance(t,ast.BinOp):
        return '('+emit(t.left,b)+{ast.Add:' + ',ast.Mult:' * '}[type(t.op)]+emit(t.right,b)+')'
    key=t.func.id
    if key=='ex':
        out=emit(t.args[-1],b)
        for v in reversed(t.args[:-1]):
            out=('(someId db (fun '+v.id+' => '+out+'))' if b else '(∃ '+v.id+' ∈ db.ids, '+out+')')
        return out
    args=[emit(a,b) for a in t.args]
    if key in base:
        assert len(args)==sig[key],(key,args)
        deps.add(key)
        return '('+key+('B' if b else 'P')+' db '+' '.join(args)+')'
    assert not key.startswith('R'),key
    schema.setdefault(key,args)
    assert len(args)==len(schema[key]),key
    leaves.add(key)
    return ('(scan db "' if b else '(fact db "')+key+'" ['+', '.join(args)+'])'
schema={}
for fn in sorted(Path('model').glob('*.rules')):
    mod='E2E'+fn.stem
    lines=fn.read_text().splitlines()
    out='import TriAI.'+prev+'\n'+''.join('import TriAI.'+l[1:]+'\n' for l in lines if l.startswith('+'))
    out+='\nnamespace TriAI.E2E\n\nset_option maxHeartbeats 3000000\n\n\n'
    for l in lines:
        if not l.strip() or l.startswith(('#','+')):continue
        lhs,expr,note=l.split('|')
        name,*args=lhs.split()
        deps,leaves=set(),set()
        par='(db : Base) ('+' '.join(args)+' : Nat)'
        inv=' db '+' '.join(args)
        if expr.startswith('@'):
            ref,*more=expr[1:].split()
            deps.update([ref]+more)
            if name.startswith('R'):raise ValueError(name)
            if name=='typed':schema.update(typeVariable=['expr'],literalType=['expr','typ'],sameType=['expr','other']);leaves.update(['typeVariable','typeDecl','sameType','literalType','renderedType'])
            if name=='proved':leaves.update(['ruleHead','premise'])
            out+=Path('model/'+name+'.inc').read_text()+'\n'
            boolExpr=propExpr=''
        else:
            astree=ast.parse(expr,mode='eval').body
            boolExpr=emit(astree,True);propExpr=emit(astree,False)
            out+=f'-- {note}\ndef {name}P {par} : Prop :=\n  {propExpr}\n\ndef {name}B {par} : Bool :=\n  {boolExpr}\n\n'
            out+=f'theorem {name}_correct {par} :\n    {name}B{inv} = true ↔ {name}P{inv} := by\n'
            simp=['and_assoc','or_assoc','scan_ok','someId_ok','Bool.and_eq_true','Bool.or_eq_true','neg_ok','decide_eq_true_eq']+[d+'_correct' for d in sorted(deps)]
            out+='  simp only ['+name+'B, '+name+'P,\n    '+', '.join(simp)+']\n\n'
        assert name not in base,name
        base[name]=leaves.union(*(base[k] for k in deps))
        sig[name]=len(args)
        args0=' '.join(args)
        known=sorted(base[name])
        proof_args=''.join(f'\n    (h_{col} : scan db "{col}" = scan alt "{col}")' for col in known)
        out+=f'-- Changing any other base tables preserves this answer.\ntheorem {name}_reads (db alt : Base) (_domainEq : db.ids = alt.ids){proof_args} :\n    {name}B db = {name}B alt := by\n'
        joins=[]
        for dep in sorted(deps):
            joins.append('('+dep+'_reads db alt _domainEq '+' '.join('h_'+k for k in sorted(base[dep]))+')')
        out+='  funext '+args0+'\n'
        more={'typed':['typeTestB','types','vars'],'proved':['seeds','ground']}.get(name,[])
        lemmas=[name+'B','someId','_domainEq']+more+joins+['h_'+k for k in sorted(leaves)]
        out+='  simp only ['+',\n    '.join(lemmas)+']\n\n'

        if re.fullmatch(r'R\d\d',name):
            meta[int(name[1:])]=dict(note=note,base=' · '.join(sorted(base[name])),formula=html.escape(lhs+' ⇔ '+expr),module=mod)
    Path('TriAI/'+mod+'.lean').write_text(out+'end TriAI.E2E\n')
    prev=mod
Path('model/index.json').write_text(json.dumps(meta,ensure_ascii=False,indent=2)+'\n')
Path('model/columns.txt').write_text(''.join(k+'('+', '.join(v)+')\n' for k,v in sorted(schema.items())))
# Closed query grammar over the checked atomic relations. Build typed tuples
# directly, so the wrong arity is rejected by Lean before execution.
def point(i):
    return f'R{i:02}'
assert sorted(meta)==list(range(1,86))
out='''import TriAI.E2EH

namespace TriAI.Business
open TriAI.E2E

inductive Atom where
'''
for i in sorted(meta):
    out+='  | '+point(i)+' '+ ' '.join(f'(a{j} : Nat)' for j in range(sig[point(i)]))+'\n'
for mode,ty in [('B','Bool'),('P','Prop')]:
    out+=f'\ndef answer{mode} (db : Base) : Atom → {ty}\n'
    for i in sorted(meta):
        n=point(i);vs=' '.join(f'a{j}' for j in range(sig[n]))
        out+=f'  | .{n} {vs} => {n}{mode} db {vs}\n'
out+='''
theorem atoms (db : Base) (q : Atom) : answerB db q = true ↔ answerP db q := by
  cases q with
'''
for i in sorted(meta):
    n=point(i)
    out+=f'  | {n} '+ ' '.join(f'a{j}' for j in range(sig[n])) + f' => exact {n}_correct db '+ ' '.join(f'a{j}' for j in range(sig[n]))+'\n'
out+='''
-- Parametric queries permit joins using a shared variable. Logical negation
-- concerns recorded membership, not truth about an unobserved world.
inductive Question where
  | atom (a : Atom)
  | both (p q : Question)
  | either (p q : Question)
  | absent (p : Question)
  | witness (p : Nat → Question)

def answer (db : Base) : Question → Bool
  | .atom a => answerB db a
  | .both p q => answer db p && answer db q
  | .either p q => answer db p || answer db q
  | .absent p => !(answer db p)
  | .witness p => db.ids.any fun x => answer db (p x)

def meaning (db : Base) : Question → Prop
  | .atom a => answerP db a
  | .both p q => meaning db p ∧ meaning db q
  | .either p q => meaning db p ∨ meaning db q
  | .absent p => ¬ meaning db p
  | .witness p => ∃ x ∈ db.ids, meaning db (p x)

theorem sufficient (db : Base) (q : Question) :
    answer db q = true ↔ meaning db q := by
  induction q with
  | atom a => exact atoms db a
  | both p q hp hq => simp only [answer, meaning, Bool.and_eq_true,hp,hq]
  | either p q hp hq => simp only [answer,meaning,Bool.or_eq_true,hp,hq]
  | absent p ih => simp only [answer,meaning,neg_ok,ih]
  | witness p ih => simp only [answer,meaning,List.any_eq_true,ih]

def collect (db : Base) (q : Nat → Question) :=
  db.ids.filter fun i => answer db (q i)

theorem allAnswers (db : Base) (q : Nat → Question) (i : Nat) :
    i ∈ collect db q ↔ i ∈ db.ids ∧ meaning db (q i) := by
  simp only [collect,List.mem_filter,sufficient]

-- Why is this caller subject to review? Join old code and decision evidence.
def reviewReason (t f g decision optionId rationale : Nat) : Question :=
  .witness fun frag => .both (.atom (.R19 t f g))
    (.both (.atom (.R62 t g decision optionId rationale frag))
      (.atom (.R74 t frag decision g)))

theorem reviewCorrect (db : Base) (t f g d o r : Nat) :
    answer db (reviewReason t f g d o r) = true ↔ ∃ i ∈ db.ids,
    R19P db t f g ∧ R62P db t g d o r i ∧ R74P db t i d g :=
  sufficient db (reviewReason t f g d o r)

end TriAI.Business
'''
Path('TriAI/Business.lean').write_text(out)
# Connect the individual read-set lemmas to the executable incremental system.
out='''import TriAI.Business
namespace TriAI.Support
open TriAI.E2E TriAI.Business
set_option maxHeartbeats 8000000

def arities : List (String × Nat) := [
  '''+',\n  '.join(f'("{k}", {len(xs)})' for k,xs in sorted(schema.items()))+''']

def deps : Atom → List String
'''
for i in sorted(meta):
    n=point(i)
    out+='  | .'+n+' '+' '.join('_' for _ in range(sig[n]))+' => ['+', '.join('"'+k+'"' for k in sorted(base[n]))+']\n'
out+='''
theorem support (a b : Base) (dom : a.ids = b.ids) (q : Atom)
    (same : ∀ k ∈ deps q, scan a k = scan b k) :
    answerB a q = answerB b q := by
  cases q with
'''
for i in sorted(meta):
    n=point(i)
    args=' '.join(f'x{j}' for j in range(sig[n]))
    out+='  | '+n+' '+args+' =>\n    simp only [deps] at same\n    have e := '+n+'_reads a b dom\n'
    for k in sorted(base[n]):
        out+='      (same "'+k+'" (by decide))\n'
    out+=f'    change {n}B a {args} = {n}B b {args}\n    rw [e]\n'
Path('TriAI/Support.lean').write_text(out+'\nend TriAI.Support\n')
