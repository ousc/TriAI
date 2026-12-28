import {ServiceError} from '../../api/contracts'

const arities={R56:3,R57:3,R58:3,R59:3,R60:4,R61:4,R62:6,R63:3,R64:3,R73:3,R75:3}
type Relation=keyof typeof arities
type Candidate=[string,string,'candidate'|'published'|'rejected']
type Proof=[Relation,string[]]
export type DocumentRow={
  snapshot:string;doc:string;name:string;revision:string;fragment:string;start:string;end:string;text:string
  heading:[string,string]|null;state:0|1|2;prior:string|null;proofs:Proof[];candidates:Candidate[]
}
const id=(x:unknown):x is string=>typeof x==='string'&&/^(0|[1-9][0-9]*)$/.test(x)
const clean=(x:unknown):x is string=>typeof x==='string'&&!!x.trim()&&
  !/[\p{Cc}\p{Cs}]/u.test(x.replace(/[\t\n\r]/g,''))

export function documentRows(input:unknown):DocumentRow[]{
  if(!Array.isArray(input)||input.length>32)throw new ServiceError('BAD_FRAME')
  const seen=new Set<string>()
  return input.map((row):DocumentRow=>{
    if(!Array.isArray(row)||row.length!==13)throw new ServiceError('BAD_FRAME')
    const [snapshot,doc,name,revision,fragment,start,end,text,heading,state,prior,proofs,candidates]=row
    if(!id(snapshot)||!id(doc)||!clean(name)||!clean(revision)||!id(fragment)||!id(start)||!id(end)||
      start.length>20||end.length>20||!clean(text)||new TextEncoder().encode(text).length>16384||
      BigInt(end)-BigInt(start)!==BigInt(new TextEncoder().encode(text).length)||
      heading!==null&&(!Array.isArray(heading)||heading.length!==2||!heading.every(clean))||
      ![0,1,2].includes(state)||prior!==null&&(!id(prior)||prior===snapshot)||
      !Array.isArray(proofs)||proofs.length>66||!Array.isArray(candidates)||candidates.length>64||
      seen.has(snapshot+':'+fragment))throw new ServiceError('BAD_FRAME')
    seen.add(snapshot+':'+fragment)
    const links=proofs.map((proof):Proof=>{
      if(!Array.isArray(proof)||proof.length!==2||typeof proof[0]!=='string'||!Object.hasOwn(arities,proof[0]))
        throw new ServiceError('BAD_FRAME')
      const relation=proof[0] as Relation,args=proof[1]
      if(!Array.isArray(args)||args.length!==arities[relation]||!args.every(id)||
        relation!=='R64'&&relation!=='R75'&&args[0]!==snapshot||
        ['R56','R57','R60','R61','R64','R75'].includes(relation)&&args[1]!==fragment||
        relation==='R62'&&args[5]!==fragment||
        relation==='R63'&&args[1]!==doc&&args[2]!==doc)throw new ServiceError('BAD_FRAME')
      return [relation,args]
    })
    const items=candidates.map((candidate):Candidate=>{
      if(!Array.isArray(candidate)||candidate.length!==3||!id(candidate[0])||!id(candidate[1])||
        !['candidate','published','rejected'].includes(candidate[2]))throw new ServiceError('BAD_FRAME')
      return [candidate[0],candidate[1],candidate[2]]
    })
    return {snapshot,doc,name,revision,fragment,start,end,text,heading:heading as DocumentRow['heading'],
      state,prior,proofs:links,candidates:items}
  })
}
