import {normalizeDirs} from './dev-scope.mjs'
import {Worker} from 'node:worker_threads'
import {homedir} from 'node:os'
import {join} from 'node:path'
import {openBatch} from './dev-pipeline.mjs'

const root=join(homedir(),'Library/Application Support/com.ousc.triai/dev-host/production')
const jobs=new Map(),failed=new Set()
let queue=Promise.resolve()
function schedule(pins,kind){
 const key=JSON.stringify([kind,pins.map(p=>[p.repo,p.commit,...normalizeDirs(p.includeDirs)]).sort()])
 if(jobs.has(key))return
 if(failed.has(key))throw Error('INDEX_NOT_READY')
 const task=queue.then(()=>new Promise((resolve,reject)=>{
  const worker=new Worker(new URL('./dev-discover-worker.mjs',import.meta.url),{
   workerData:{root,pins,kind},resourceLimits:{maxOldGenerationSizeMb:1024}
  })
  let done=false
  worker.on('message',v=>{done=v==='ready'})
  worker.once('error',reject)
  worker.once('exit',code=>code===0&&done?resolve():reject(Error('BUILD')))
 }))
 queue=task.catch(()=>failed.add(key)).finally(()=>jobs.delete(key))
 jobs.set(key,queue)
}
export function discoverQuery(session,{repo,commit,path,line,limit=50,offset=0}){
 if(!Number.isSafeInteger(offset)||offset<0||!Number.isSafeInteger(limit)||limit<1||limit>100)throw Error('BAD_FRAME')
 const byName=new Map(),pins=[]
 for(const e of session.local.values()){
  const name=e.item.name
  if(byName.has(name))throw Error('AMBIGUOUS')
  const b=name===repo?e.item.branches.find(b=>b.commit===commit):e.item.branches[0]
  if(!b)throw Error('FORBIDDEN')
  byName.set(name,{repoId:e.hash,url:e.item.url,branch:b.name})
  pins.push({includeDirs:normalizeDirs(e.item.includeDirs),repo:name,commit:b.commit,cwd:e.offline??e.repo})
 }
 if(!byName.has(repo))throw Error('FORBIDDEN')
 const items=[]
 let total=0,pending=false
 const endpoint=s=>({...s,...byName.get(s.repo),excerpt:s.excerpt.slice(0,500)})
 for(const kind of ['docs','code']){
  const store=openBatch(root,pins,kind)
  try{
   if(!store.summary().published){schedule(pins,kind);pending=true;continue}
   const part=store.query({repo,path,line,limit:limit-items.length,offset:Math.max(offset-total,0)})
   total+=part.total
   for(const row of part.items)items.push({...row,from:endpoint(row.from),to:endpoint(row.to)})
  }finally{store.close()}
 }
 return {items,total,pending}
}

// Freeze the available streams for continuation pages. Newly published
// streams become visible on refresh, never in the middle of a cursor.
export function atlasPage(pins,{repo,path,offset,batches}){
 const items=[],active=[],warnings=[]
 let total=0,pending=false,cursor=offset
 // Cursor offsets count raw records. Bound work even for a publication
 // dominated by hyperlinks and never send those excerpts to the map.
 const budget=4096,limit=512
 for(const kind of ['docs','code']){
  if(offset&&(!Array.isArray(batches)||!batches.includes(kind)))continue
  const store=openBatch(root,pins,kind)
  try{
   const summary=store.summary()
   if(!summary.published){
    if(offset)throw Error('STALE')
    try{schedule(pins,kind);pending=true}
    catch{warnings.push((kind==='docs'?'文档':'代码')+'关联尚未就绪')}
    continue
   }
   active.push(kind)
   const base=total
   total+=repo===undefined&&path===undefined?summary.total:store.query({repo,path,limit:0}).total
   while(cursor<total&&items.length<limit&&cursor-offset<budget){
    const part=store.query({repo,path,limit:Math.min(limit,budget-(cursor-offset)),offset:cursor-base})
    if(!part.items.length)throw Error('STALE')
    for(const row of part.items){
     cursor++
     if(row.kind==='章节引用')continue
     items.push({...row,stream:kind})
     if(items.length===limit)break
    }
   }
  }finally{store.close()}
 }
 return {items,total,pending,batches:active,warnings,next:cursor<total?cursor:null}
}
