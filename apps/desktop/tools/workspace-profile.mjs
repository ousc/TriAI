import {realpath,mkdir,readFile,rename,writeFile,readdir} from 'node:fs/promises'
import {join,dirname} from 'node:path'
import {clone} from './dev-clone.mjs'
import {createHash} from 'node:crypto'
import {identity,restoreGrants,source,indexJobs} from './dev-source.mjs'
import {normalizeDirs} from './dev-scope.mjs'
import {sync} from './dev-sync.mjs'

const profiles=new Map()
const root=process.env.TRIAI_STATE
const fail=code=>{throw Error(code)}
async function init(id,store,index,allowed){
 const dir=join(root,id)
 const file=join(dir,'settings.json')
 let settings=await readFile(file,'utf8').then(JSON.parse).catch(e=>{
  if(e.code!=='ENOENT')throw e
  return {scopes:{},removed:[],folder:'repositories'}
 })
 const session={web:true,namespace:id,canSync:()=>['read','index','sync'].every(r=>allowed(id,r))}
 await restoreGrants(session,id)
 let writer=Promise.resolve()
 function update(change){
  const pending=writer.then(async()=>{
   const next=structuredClone(settings)
   await change(next)
   await mkdir(dir,{recursive:true,mode:0o700})
   await writeFile(file+'.tmp',JSON.stringify(next),{mode:0o600})
   await rename(file+'.tmp',file)
   settings=next
  })
  writer=pending.catch(()=>{})
  return pending
 }
 session.cacheRoot=async()=>{
  const path=join(dir,settings.folder)
  await mkdir(path,{recursive:true,mode:0o700})
  return realpath(path)
 }
 session.storage=async({op,folder})=>{
  if(op==='choose'||op==='reset'){
   const name=op==='reset'?'repositories':folder
   if(typeof name!=='string'||!/^[-_\p{L}\p{N} ]{1,100}$/u.test(name)||!name.trim())fail('BAD_DIRECTORY')
   await update(async next=>{
    await mkdir(join(dir,name),{recursive:true,mode:0o700})
    next.folder=name
   })
  }else if(op!=='status')fail('BAD_FRAME')
  return {path:settings.folder,custom:settings.folder!=='repositories'}
 }
 session.base=()=>store.repositories.filter(r=>!settings.removed.includes(r.url)).map(r=>({
  ...r,includeDirs:settings.scopes[r.repoId]??r.includeDirs
 }))
 session.snapshot=row=>session.base().find(r=>r.name===row.name&&(!row.url||r.url===row.url))
 session.planTarget=row=>{
  const item=session.snapshot(row)
  if(item?.branches.some(b=>b.name===row.branch))return {item,hash:item.repoId,snapshot:true}
 }
 const history=new Map()
 session.activate=async row=>{
  const item=session.snapshot(row)
  if(!item?.branches.some(b=>b.name===row.branch))fail('STALE')
  const hash=createHash('sha256').update(id+identity(item)).digest('hex')
  const repo=join(await session.cacheRoot(),hash)
  return {hash,item,repo,origin:item.url}
 }
 session.historyFor=async row=>{
  const entry=await session.activate(row)
  const key=JSON.stringify([entry.repo,row.branch,entry.item.includeDirs])
  if(!history.has(key)){
   history.set(key,clone(entry.item.url,entry.repo,[row.branch],session)
    .then(()=>({local:new Map([[identity(entry.item),{...entry,offline:entry.repo}]])}))
    .catch(error=>{history.delete(key);throw error}))
  }
  return history.get(key)
 }
 session.publication={store,index}
 session.authorize=async args=>{
  if(args.items!==undefined&&(!Array.isArray(args.items)||args.items.length)||!Array.isArray(args.remotes)||!args.remotes.length)fail('BAD_FRAME')
  for(const r of args.remotes){
   if(r.local||!/^https:\/\/(github\.com|gitcode\.com)\/[\w.-]+\/[\w.-]+$/.test(r.url))fail('BAD_ADDRESS')
  }
  const remote=args.remotes.filter(r=>!store.repositories.some(b=>b.url===r.url&&b.name===r.name&&!r.pins&&r.branches.every(n=>b.branches.some(ref=>ref.name===n))))
  if(remote.length)await source(session,'authorize',{remotes:remote})
  await update(next=>{next.removed=next.removed.filter(url=>!args.remotes.some(r=>r.url===url))})
  return true
 }
 session.remove=async args=>{
  if(!Array.isArray(args.urls)||args.names?.length)fail('BAD_FRAME')
  await source(session,'revoke',args)
  await update(next=>{next.removed=[...new Set([...next.removed,...store.repositories.filter(r=>args.urls.includes(r.url)).map(r=>r.url)])]})
  await sync(session,{op:'prune'})
  return true
 }
 session.jobsFor=async args=>{
  const edits=[],add=[]
  for(const item of args.add??[]){
   const repo=session.snapshot(item)
   if(!repo||session.local.has(identity(item)))add.push(item)
   if(repo&&item.includeDirs!==undefined&&repo.branches.some(b=>b.name===item.branch)){
    const dirs=normalizeDirs(item.includeDirs)
    if(dirs.length&&!session.local.has(identity(item)))await index.countFiles(repo.name,dirs)
    edits.push([repo.repoId,dirs])
   }
  }
  if(edits.length)await update(next=>{
   for(const [key,dirs] of edits)next.scopes[key]=dirs
  })
  const live=await indexJobs(session,{...args,add:add.length?add:undefined})
  const jobs=[]
  for(const row of session.base()){
   const {name,url,includeDirs,branches:[{name:branch,commit}]}=row
   if(live.some(j=>!j.sync&&j.url===url&&j.branch===branch))continue
   const pin=index.repositories.find(r=>r.repo===name&&r.commit===commit)
   if(session.local.get(identity(row))?.item.branches.some(b=>b.name===branch&&b.commit!==commit))continue
   const files=includeDirs?.length?await index.countFiles(name,includeDirs):pin.count
   jobs.push({name,url,branch,commit,includeDirs,id:name+'@'+commit,status:'done',step:'已索引',files,sharedSnapshot:true})
  }
  return [...jobs,...live]
 }
 session.catalog=async args=>{
  const rows=new Map(session.base().map(r=>[r.url,r]))
  const live=await source(session,'local',args)
  for(const r of live){
   const old=rows.get(r.url)
   rows.set(r.url,{...r,branches:[...r.branches,...(old?.branches??[]).filter(b=>!r.branches.some(x=>x.name===b.name))]})
  }
  return [...rows.values()]
 }
 session.schedule=async args=>{
  if(args.op!=='list'){
   await mkdir(dirname(session.receipt),{recursive:true,mode:0o700})
   await update(next=>{next.schedule=true})
  }
  return sync(session,args)
 }
 await sync(session,{op:'list'})
 return session
}
function profile(id,store,index,allowed){
 if(!profiles.has(id))profiles.set(id,init(id,store,index,allowed).catch(e=>{profiles.delete(id);throw e}))
 return profiles.get(id)
}
export {profile as current}
export async function resume(store,index,allowed){
 for(const id of await readdir(root)){
  if(!/^[a-f0-9]{64}$/.test(id))continue
  const saved=await readFile(join(root,id,'settings.json'),'utf8').catch(()=>null)
  if(saved&&JSON.parse(saved).schedule)await profile(id,store,index,allowed)
 }
}
