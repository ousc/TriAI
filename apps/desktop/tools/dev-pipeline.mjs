// Built-in rules only. Never load executable plugins from an indexed checkout.
import {createHash} from 'node:crypto'
import {readFileSync} from 'node:fs'
import {join} from 'node:path'
import {openBatch as candidates,produce as discover} from './dev-production.mjs'
import {openStore} from './dev-discover-store.mjs'
import {createReader} from './dev-discover-files.mjs'
import {discoverGenerated} from './dev-discover-generated.mjs'
import {verifyCode} from './dev-verify-code.mjs'
import {verifyCall} from './dev-verify-calls.mjs'
import {verifyDocs} from './dev-verify-docs.mjs'
import {verifyClauses,verifyGrammar} from './dev-verify-clauses.mjs'
import {discoverClauses} from './dev-discover-clauses.mjs'

// A cached judgement may depend only on its two whole files and the claim.
// Discovery still rechecks global uniqueness and candidate existence at each pin.
const rules={
 docs:{verify:[verifyDocs,verifyClauses,verifyGrammar],extra:[discoverClauses],sources:['verify-docs','verify-clauses','discover-clauses']},
 code:{verify:[verifyCode,verifyCall],extra:[discoverGenerated],sources:['verify-code','verify-calls','ffi','discover-generated']}
}
const digest=x=>createHash('sha256').update(JSON.stringify(x)).digest('hex')
function directory(root,kind){
 if(!Object.hasOwn(rules,kind))throw Error('BAD_FRAME')
 const files=['pipeline','production','discover-files','discover-store','discover-'+kind,...rules[kind].sources]
 const sources=files.map(n=>readFileSync(new URL('./dev-'+n+'.mjs',import.meta.url),'utf8'))
 // C++ call-shape evidence depends on the pinned parser and grammar versions.
 if(kind==='code')sources.push(readFileSync(new URL('../package.json',import.meta.url),'utf8'))
 return join(root,digest(sources))
}
export function openBatch(root,pins,kind){
 return openStore(directory(root,kind),pins)
}
export async function produce(root,pins,kind,progress=()=>{},current=()=>true,{cold=false}={}){
 const dir=directory(root,kind),store=openStore(dir,pins),reader=createReader(pins)
 let raw,checked=0,reused=0,promoted=0
 try{
  if(store.summary().published)return store.summary()
  await discover(root,pins,kind,progress,current)
  raw=candidates(root,pins,kind)
  if(!raw.summary().published)throw Error('STALE')
  const verify=async row=>{
   if(!current())throw Error('STALE')
   const from=await reader.validate(row.from),to=await reader.validate(row.to)
   for(const pt of [from,to]){
    const old=pt===from?row.from:row.to
    if(old.digest&&(old.digest!==pt.digest||old.excerpt!==pt.excerpt))throw Error('STALE')
   }
   checked++
   if(row.status==='verified')return store.add({...row,from,to})
   const key=digest([row.kind==="protocol"?pins.map(p=>[p.repo,p.commit]).sort():null,row.kind,row.claim,...[from,to].map(({repo,path,start,end,digest})=>[repo,path,start,end,digest])])
   let result=cold?undefined:store.judgement(key)
   if(result!==undefined)reused++
   else{
    result=null
    for(const rule of rules[kind].verify){
     const verdict=await rule({...row,from,to},reader.read)
     if(verdict){
      result=typeof verdict==='string'?{kind:row.kind,claim:verdict}:verdict
      break
     }
    }
    store.remember(key,result)
   }
   if(result){
    promoted++
    const {claim,kind,reverse,definitionSide,definitionLine}=result
    if(definitionSide){
     const anchor=definitionSide==='to'?to:from
     Object.assign(anchor,await reader.validate({...anchor,start:definitionLine,end:definitionLine}))
    }
    return store.add({from:reverse?to:from,to:reverse?from:to,kind,claim,status:'verified'})
   }
   store.add({...row,from,to})
  }
  const count=raw.summary().total
  for(let offset=0;offset<count;offset+=256){
   for(const row of raw.query({offset,limit:256}).items)await verify(row)
  }
  const docs=()=>reader.files({accept:path=>/\.(md|mdx|markdown|mdown)$/i.test(path)})
  for(const extra of rules[kind].extra)for await(const row of extra(kind==='docs'?docs:reader.files))await verify(row)
  if(!current()||directory(root,kind)!==dir)throw Error('STALE')
  return {...store.finish(),checked,reused,promoted}
 }finally{raw?.close();reader.close();store.close()}
}
