import {startTask,taskSignal} from './dev-task.mjs'
import {preserveHistory,identity,jobKey,saveGrants,git,buildIndex,completedJob} from './dev-source.mjs'
import {clone,fetchHeads} from './dev-clone.mjs'
import {safeOrigin} from './dev-origin.mjs'
import {readFile,realpath,rename,writeFile,lstat} from 'node:fs/promises'
import {join} from 'node:path'
import {randomUUID} from 'node:crypto'

const fail=code=>{throw Error(code)}
const valid=t=>typeof t==='string'&&/^([01]\d|2[0-3]):[0-5]\d$/.test(t)
function next(time){
 const [h,m]=time.split(':').map(Number)
 const date=new Date()
 date.setHours(h,m,0,0)
 if(+date<=Date.now())date.setDate(date.getDate()+1)
 return +date
}
function target(session,row){
 const entry=session.local.get(identity(row))
 if(entry?.item.branches.some(ref=>ref.name===row.branch))return entry
 return session.planTarget?.(row)
}
export async function fetchBranches(session,entry,branches){
 const {repo,item}=entry
 if(await realpath(repo)!==repo)fail('STORAGE_UNAVAILABLE')
 if(item.url)return (await clone(item.url,repo,branches,session)).branches
 // Native local imports have git-init's platform specific core settings, not
 // the fixed config used by HTTPS imports. Reject includes and URL rewrites.
 const file=join(repo,'config')
 if(!(await lstat(file)).isFile()||await realpath(file)!==file)fail('STORAGE_UNAVAILABLE')
 const config=(await git(repo,'config','--file',file,'--no-includes','--null','--list')).toString().split('\0').filter(Boolean)
 let url
 for(const pair of config){
  const i=pair.indexOf('\n'),key=pair.slice(0,i)
  if(key==='remote.origin.url'&&url===undefined)url=safeOrigin(pair.slice(i+1))
  else if(!/^core\.(repositoryformatversion|filemode|bare|ignorecase|precomposeunicode|symlinks|logallrefupdates)$/.test(key))fail('STORAGE_UNAVAILABLE')
 }
 if(!url)fail('NO_ORIGIN')
 if(entry.origin!==undefined&&entry.origin!==url)fail('STALE')
 return fetchHeads(repo,url,branches,session)
}

function enqueue(session,row){
 if(session.canSync&&!session.canSync())return
 if(row.status==='running')return
 const key=identity(row),entry=target(session,row)
 if(!entry)fail('FORBIDDEN')
 const {branch}=row
 delete row.targetCommit
 const execute=startTask(row)
 session.queue=(session.queue??Promise.resolve()).then(async()=>{
  try{
   await execute(async progress=>{
   const current=entry.snapshot?await session.activate(row):target(session,row)
   if(!current||!entry.snapshot&&current.repo!==entry.repo)fail('STALE')
   progress('同步仓库')
   const [ref]=await fetchBranches(session,current,[branch])
   const validEntry=()=>entry.snapshot?!session.local.has(key)&&session.planTarget(row)?.hash===entry.hash:session.local.get(key)===current
   if(!validEntry())fail('STALE')
   const update=refs=>refs.map(v=>v.name===branch?ref:v)
   const item={...current.item,branches:update(current.item.branches)}
   const candidate={...current,item,available:current.available&&update(current.available)}
   // The live session continues to resolve the previous commit during build.
   row.targetCommit=ref.commit
   const result=await buildIndex({local:new Map([[key,candidate]])},{...row,commit:ref.commit},progress)
   taskSignal()?.throwIfAborted()
   row.cancellable=false
   if(result.release!==ref.commit||!Number.isSafeInteger(result.files))fail('BUILD')
   if(session.authorizing||!validEntry()||session.canSync&&!session.canSync())fail('STALE')
   session.authorizing=true
   try{
    await saveGrants(session,new Map(session.local).set(key,candidate))
    session.jobs??=new Map()
    session.jobs.set(jobKey(item,branch),{includeDirs:item.includeDirs,name:item.name,url:item.url,branch,commit:ref.commit,...completedJob(result)})
    preserveHistory(session,candidate,session.jobs.get(jobKey(item,branch)))
    Object.assign(row,{status:'done',step:'已同步',commit:ref.commit})
   }finally{session.authorizing=false}
   })
  }catch(e){
   row.status='failed';row.step='同步失败'
   row.error=['NO_ORIGIN','BAD_BRANCH','FETCH_FAILED','STORAGE_UNAVAILABLE','STALE'].includes(e.message)?e.message:'BUILD'
  }finally{arm(session)}
 })
}
function arm(session){
 clearTimeout(session.syncTimer)
 let first=Infinity,running=false
 for(const [key,row] of session.plans){
  if(!target(session,row)){session.plans.delete(key);continue}
  if(row.status==='running')running=true
  if(row.time)first=Math.min(first,row.next)
 }
 session.syncActive=running||Number.isFinite(first)
 if(!Number.isFinite(first)||session.syncClosed)return
 session.syncTimer=setTimeout(()=>{
  for(const row of session.plans.values()){
   if(row.time&&row.next<=Date.now()&&target(session,row)){
    row.next=next(row.time)
    enqueue(session,row)
   }
  }
  arm(session)
 },Math.max(first-Date.now(),0))
 session.syncTimer.unref()
}
async function persist(file,plans){
 const tmp=file+'.'+randomUUID()
 await writeFile(tmp,JSON.stringify(plans.map(({name,url,branch,hash,time})=>({name,url,branch,hash,time}))),{flag:'wx',mode:0o600})
 await rename(tmp,file)
}
async function handle(session,args){
 const file=session.receipt+'.plans'
 if(!session.plans){
  const saved=await readFile(file,'utf8').catch(e=>{if(e.code!=='ENOENT')throw e;return '[]'})
  session.plans=new Map()
  for(const row of JSON.parse(saved)){
   if(valid(row.time)&&(target(session,row)?.hash===row.hash||session.planTarget?.(row)?.hash===row.hash))
    session.plans.set(jobKey(row,row.branch),{...row,next:next(row.time)})
  }
 }
 const {op,branch,time}=args
 if(op==='prune'){
  arm(session)
  await persist(file,[...session.plans.values()].filter(row=>row.time))
 }else if(op!=='list'){
  const entry=target(session,args)
  if(!entry)fail('FORBIDDEN')
  const {name,url}=entry.item,key=jobKey(entry.item,branch)
  const row=session.plans.get(key)??{name,url,branch,hash:entry.hash}
  if(args.id!==undefined&&row.id!==args.id)fail('STALE')
  if(op==='run')enqueue(session,row)
  else{
   if(op!=='remove'&&(op!=='save'||!valid(time)))fail('BAD_FRAME')
   const plans=[...session.plans.entries()].filter(([k,p])=>k!==key&&p.time&&target(session,p)).map(([,p])=>p)
   if(op==='save')plans.push({...row,time})
   await persist(file,plans)
   if(op==='save')Object.assign(row,{time,next:next(time)})
   else{delete row.time;delete row.next}
  }
  if(row.status||row.time)session.plans.set(key,row)
  else session.plans.delete(key)
 }
 arm(session)
 return [...session.plans.values()].map(({hash,...row})=>row)
}
export function sync(session,args){
 const work=(session.syncWrite??Promise.resolve()).then(()=>handle(session,args))
 session.syncWrite=work.catch(()=>{})
 return work
}
