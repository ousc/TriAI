import {parseManifest,type ManifestItem} from './RepositoryManifest'
import {links,type ManualLink,type Span} from '../documents/linkStore'
import {localRepositories} from '../../browser-dev/local'
import {restoreCross} from '../assistant/crossEvidence'

// The signed-in reader already has the published objects. Restore the exact
// pins and annotations without unpacking gigabytes of source into the page.
export async function restoreBundle(file:File,load:(rows:ManifestItem[])=>void){
 const stream=file.stream().pipeThrough(new DecompressionStream('gzip')).getReader()
 let buf:Uint8Array=new Uint8Array()
 const decoder=new TextDecoder()
 async function read(n:number){
  const data=new Uint8Array(n)
  let pos=0
  while(pos<n){
   if(!buf.length){
    const chunk=await stream.read()
    if(chunk.done)throw Error('BAD_FRAME')
    buf=chunk.value
   }
   const take=Math.min(buf.length,n-pos)
   data.set(buf.subarray(0,take),pos);pos+=take;buf=buf.subarray(take)
  }
  return data
 }
 async function part(name:string){
  const h=await read(512)
  if(decoder.decode(h.subarray(0,100)).split('\0')[0]!==name)throw Error('BAD_FRAME')
  const size=parseInt(decoder.decode(h.subarray(124,136)),8)
  if(!Number.isSafeInteger(size)||size<0||size>file.size*1032)throw Error('BAD_FRAME')
  const result=decoder.decode(await read(size))
  await read((512-size%512)%512)
  return result
 }
 try{
  const rows=parseManifest(await part('repositories.json'))
  type Pin={name:string;branch:string;commit:string;url:string}
  const info=JSON.parse(await part('bundle.json')) as {format:string;version:number;pins:Pin[]}
  if(info.format!=='triAI.bundle'||info.version!==1||!Array.isArray(info.pins))throw Error('BAD_FRAME')
  const annotations=JSON.parse(await part('links.json')) as (ManualLink&{from:Span&{repo:string;commit:string};to:Span&{repo:string;commit:string};claim?:string})[]
  if(!Array.isArray(annotations))throw Error('BAD_FRAME')
  const grants=await localRepositories()
  const current=info.pins.every(p=>grants.some(r=>r.name===p.name&&r.url===p.url&&r.branches.some(b=>b.commit===p.commit&&b.name===p.branch)))
  if(!current){load(rows);return '请先导入对应版本，再恢复关联'}
  for(const row of annotations){
   if(!['manual','agent'].includes(row.origin)||!['关联','引用'].includes(row.kind))throw Error('BAD_FRAME')
   const pin=info.pins.find(p=>p.name===row.from.repo&&p.commit===row.from.commit)
   if(!pin||!info.pins.some(p=>p.name===row.to.repo&&p.commit===row.to.commit))throw Error('STALE')
   if(row.claim&&row.origin==='agent'){
    await restoreCross(row,grants)
    continue
   }
   if(row.from.repo!==row.to.repo||row.from.commit!==row.to.commit)throw Error('STALE')
   const scope=JSON.stringify(pin.url?['url',pin.url,pin.commit]:[pin.name,pin.commit])
   const same=(a:Span,b:Span)=>a.path===b.path&&a.digest===b.digest&&a.start===b.start&&a.end===b.end
   if(!(await links(scope)).some(l=>same(l.from,row.from)&&same(l.to,row.to)&&l.kind===row.kind)){
    await links(scope,{...row,scope,id:crypto.randomUUID()})
   }
  }
  load(rows)
  return '已匹配现有版本并恢复关联'
 }finally{await stream.cancel()}
}
