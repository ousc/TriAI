// Replay an authorized pair of snapshots without publishing the cold build
// into the user's index. Compare normalized payloads, not insertion order.
import {mkdtemp,rm} from 'node:fs/promises'
import {tmpdir} from 'node:os'
import {join} from 'node:path'
import {createHash} from 'node:crypto'
import {compareInputs} from './dev-incremental-inputs.mjs'
import {openBatch,produce} from './dev-pipeline.mjs'

const hash=row=>createHash('sha256').update(JSON.stringify(row)).digest('hex')
function scan(root,pins,kind,map){
 const batch=openBatch(root,pins,kind)
 try{
  const {total,published}=batch.summary()
  if(!published)throw Error('NOT_READY')
  const ids=[]
  for(let offset=0;offset<total;offset+=256){
   for(const row of batch.query({offset,limit:256}).items)ids.push(map(row))
  }
  if(ids.length!==total)throw Error('INCOMPLETE')
  return ids.sort()
 }finally{batch.close()}
}
export async function auditTransition(root,before,after,kind){
 const delta=await compareInputs(before,after)
 await produce(root,before,kind)
 await produce(root,after,kind)
 const temp=await mkdtemp(join(tmpdir(),'triai-independent-'))
 try{
  await produce(temp,after,kind,undefined,undefined,{cold:true})
  const independent=scan(temp,after,kind,hash)
  const current=scan(root,after,kind,hash)
  const known=new Set(current)
  let retained=0,changedEndpoints=0,contextChanges=0
  scan(root,before,kind,row=>{
   const from=delta.rebind(row.from),to=delta.rebind(row.to)
   if(!from||!to)changedEndpoints++
   else if(known.has(hash({...row,from,to})))retained++
   else contextChanges++
   return ''
  })
  if(hash(independent)!==hash(current))throw Error('INCREMENTAL_MISMATCH')
  return {files:delta.stats,retained,changedEndpoints,contextChanges,total:current.length,digest:hash(current)}
 }finally{await rm(temp,{recursive:true,force:true})}
}
