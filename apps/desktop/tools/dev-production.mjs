import {createReader} from './dev-discover-files.mjs'
import {openStore} from './dev-discover-store.mjs'
import {join} from 'node:path'
import {createHash} from 'node:crypto'
import {readFileSync} from 'node:fs'

export function openBatch(root,pins,kind){
 if(!['docs','code'].includes(kind))throw Error('BAD_FRAME')
 const version=createHash('sha256')
 for(const module of ['discover-'+kind,'discover-files','production',...(kind==='code'?['ffi']:[])])version.update(readFileSync(new URL('./dev-'+module+'.mjs',import.meta.url)))
 return openStore(join(root,version.digest('hex')),pins)
}
export async function produce(root,pins,kind,progress=()=>{},current=()=>true){
 const store=openBatch(root,pins,kind),reader=createReader(pins)
 try{
  if(store.summary().published)return store.summary()
  const {discover}=kind==='docs'?await import('./dev-discover-docs.mjs'):await import('./dev-discover-code.mjs')
  let count=0
  for await(const row of discover(reader.files)){
   if(!current())throw Error('STALE')
   const from=await reader.validate(row.from),to=await reader.validate(row.to)
   store.add({...row,from,to})
   if(++count%500===0)progress({count,stats:reader.stats})
  }
  if(!current())throw Error('STALE')
  return {...store.finish(),stats:reader.stats}
 }finally{reader.close();store.close()}
}
