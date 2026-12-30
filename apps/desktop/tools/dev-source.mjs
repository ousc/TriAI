import {image} from './source-image.mjs'
import {startTask,cancelTask,taskSignal} from './dev-task.mjs'
import {normalizeDirs,scopedGit} from './dev-scope.mjs'
import {readOrigin,setManagedOrigin,safeOrigin} from './dev-origin.mjs'
import {browserBase as base} from './dev-storage.mjs'
import {clone} from './dev-clone.mjs'
import {changes} from './dev-changes.mjs'
import {usages,projection,fileSymbols} from './dev-usages.mjs'
import {createReadStream} from 'node:fs'
import {execFile} from 'node:child_process'
import {promisify} from 'node:util'
import {open,rename,mkdtemp,readFile,writeFile,mkdir,readdir,realpath,lstat,rm} from 'node:fs/promises'
import {basename,join,extname,resolve,sep} from 'node:path'
import {homedir,tmpdir} from 'node:os'
import {pathToFileURL} from 'node:url'
import {createHash} from 'node:crypto'
const run=promisify(execFile)
const limit=8*1024*1024
const fail=code=>{throw Error(code)}
const data=join(homedir(),'Library/Application Support/com.ousc.triai')
// A local name never contains NUL. A remote alias is display-only.
function identity({name,url}){
 if(typeof name!=='string'||!name.trim()||name==='.'||name==='..'||/[\\/:\p{Cc}]/u.test(name))fail('BAD_FRAME')
 if(url==null)return name
 if(typeof url!=='string'||!url)fail('BAD_FRAME')
 return '\0remote:'+url
}
function jobKey(item,branch){
 return JSON.stringify([identity(item),branch])
}
async function git(cwd,...args){
 return gitBytes(cwd,args,32*1024*1024)
}
async function gitBytes(cwd,args,maxBuffer){
 const env={PATH:'/usr/bin:/bin',GIT_ALLOW_PROTOCOL:'file',GIT_CONFIG_GLOBAL:'/dev/null',GIT_CONFIG_NOSYSTEM:'1',GIT_TERMINAL_PROMPT:'0',GIT_NO_REPLACE_OBJECTS:'1',GIT_NO_LAZY_FETCH:'1'}
 return (await run('/usr/bin/git',['-c','core.hooksPath=/dev/null','-c','protocol.allow=never',...args],
  {cwd,env,signal:taskSignal(),encoding:'buffer',timeout:args[0]==='fetch'?1800000:120000,maxBuffer})).stdout
}
async function heads(repo){
 return (await git(repo,'for-each-ref','--format=%(objectname) %(refname:strip=2)','refs/heads')).toString().trim().split('\n').filter(Boolean).map(line=>{
   const [commit,name]=line.split(' ');return {name,commit}
 })
}
export async function capture(session,source){
 const dir=await realpath(source),name=basename(dir)
 if(!name||!(await lstat(join(dir,'.git'))).isDirectory())fail('BAD_REPOSITORY')
 const store=await base()
 if(store.startsWith(dir+sep)||dir.startsWith(store+sep))fail('STORE_INSIDE_REPOSITORY')
 const hash=createHash('sha256').update(dir).digest('hex')
 if(session.local.get(name)&&session.local.get(name).hash!==hash)fail('DUPLICATE')
 const repo=join(store,hash)
 await mkdir(store,{recursive:true,mode:0o700})
 if(await realpath(store)!==store)fail('STORAGE_UNAVAILABLE')
 await mkdir(repo,{mode:0o700}).catch(e=>{if(e.code!=='EEXIST')throw e})
 if(await realpath(repo)!==repo)fail('STORAGE_UNAVAILABLE')
 await git(repo,'init','--bare','--quiet','--template=')
 await git(repo,'fetch','--atomic','--no-tags','--no-recurse-submodules','--no-write-fetch-head','--prune','--',pathToFileURL(dir).href,'+refs/heads/*:refs/heads/*')
 const origin=await readOrigin(dir)
 await setManagedOrigin(repo,origin)
 const branches=await heads(repo)
 if(!branches.length)fail('BAD_REPOSITORY')
 const item={name,branches}
 session.local.set(name,{repo,item,hash,origin,available:branches})
 return item
}
async function pick(session,scan){
 if(session.picking)fail('BUSY')
 session.picking=true
 try{
  const selected=await run('/usr/bin/osascript',['-e','POSIX path of (choose folder with prompt "选择仓库目录")'],{timeout:120000}).catch(()=>fail('CANCELLED'))
  const dir=resolve(selected.stdout.trimEnd())
  if(!scan)return [await discover(session,dir)]
  const items=[]
  for(const ent of await readdir(dir,{withFileTypes:true})){
    if(!ent.isDirectory())continue
    const child=join(dir,ent.name)
    if(await lstat(join(child,'.git')).then(x=>x.isDirectory(),()=>false))items.push(await discover(session,child))
  }
  if(!items.length)fail('NO_REPOSITORIES')
  return items
 }finally{session.picking=false}
}
async function listBlobs(repo,commit,includeDirs){
  const blobs=new Map()
  for(const line of (await scopedGit(git,includeDirs)(repo,'ls-tree','-rz',commit)).toString().split('\0')){
   const m=line.match(/^100(?:644|755) blob ([0-9a-f]+)\t([^\x00-\x1f]+)$/)
   if(m)blobs.set(m[2],m[1])
  }
  return blobs
}
const archiveDir=hash=>{
 if(!/^[a-f0-9]{64}$/.test(hash))fail('BAD_FRAME')
 return join(data,'dev-host','history',hash)
}
async function largeNavigation({repo,dir,commit,baseline,progress,blobs,loadNavigation,includeDirs}){
 const {fork}=await import('node:child_process')
 const child=fork(new URL('./dev-navigation-worker.mjs',import.meta.url),[],{
  signal:taskSignal(),execArgv:['--no-wasm-tier-up','--no-wasm-dynamic-tiering','--max-old-space-size=1536'],
  serialization:'advanced',stdio:['ignore','ignore','ignore','ipc']
 })
 await new Promise((resolve,reject)=>{
  let ready=false
  child.once('error',reject)
  child.on('message',m=>{
   if(m.ready===blobs.size)ready=true
   else if(!taskSignal()?.aborted&&m.total===blobs.size)progress('正在建立索引 · '+m.done+'/'+m.total)
  })
  child.once('exit',code=>code===0&&ready?resolve():reject(Error('BUILD')))
  child.send({repo,dir,commit,baseline,includeDirs})
 })
 return loadNavigation({dir,commit,blobs})
}
async function archivedCommit(entry,tip,commit){
 if(typeof commit!=='string'||! /^(?:[a-f0-9]{40}|[a-f0-9]{64})$/.test(commit))return false
 const repo=await archive(entry)
 try{
  await git(repo,'merge-base','--is-ancestor',commit,tip)
  return true
 }catch(error){
  if(error.code!==1)return false
  // Another tracked branch can legitimately own the comparison commit.
  for(const ref of entry.item.branches){
   if(ref.commit===tip)continue
   try{await git(repo,'merge-base','--is-ancestor',commit,ref.commit);return true}catch{}
  }
  return false
 }
}

const captures=new WeakMap()
async function archive(entry){
 if(entry.offline)return entry.offline
 const {ensureArchive}=await import('./dev-archive.mjs')
 const tips=[...new Set(entry.item.branches.map(ref=>ref.commit))]
 const key=tips.join(':')
 if(captures.get(entry)?.key===key)return captures.get(entry).pending
 const pending=(async()=>{
  let repo
  for(const commit of tips)repo=await ensureArchive({repo:entry.repo,dir:archiveDir(entry.hash),commit})
  if(!repo)fail('ARCHIVE_INCOMPLETE')
  return repo
 })()
 captures.set(entry,{key,pending})
 try{return await pending}
 catch(error){if(captures.get(entry)?.pending===pending)captures.delete(entry);throw error}
}
const graphs=new WeakMap()
async function graphFor(entry,commit){
 const prior=graphs.get(entry)
 if(prior?.commit===commit)return prior.pending
 const pending=import('./dev-history.mjs').then(async m=>m.historyGraph({
  repo:await archive(entry),git:scopedGit(git,entry.item.includeDirs),commit,refs:entry.item.branches,
 }))
 graphs.set(entry,{commit,pending})
 try{return await pending}
 catch(error){if(graphs.get(entry)?.pending===pending)graphs.delete(entry);throw error}
}
function reachable(graph,id){
 return typeof id==='string'&&/^(?:[a-f0-9]{40}|[a-f0-9]{64})$/.test(id)&&graph.nodes.some(n=>n.commit===id)
}
// History badges read just the version and commit of the atomic manifest.
// Opening the snapshot still validates its complete file and blob inventory.
async function hasNavigation(entry,commit,version){
 const path=join(navigationDirectory(entry,commit),'navigation.json')
 try{
  if(await realpath(path)!==path)return false
  const file=await open(path,'r')
  try{
   const head=Buffer.alloc(256)
   await file.read(head,0,head.length,0)
   return head.toString().startsWith('{"version":"'+version+'","commit":"'+commit+'","entries":[')
  }finally{await file.close()}
 }catch{return false}
}
async function historyAction(entry,graph,args){
 const {treeDiff,evolution,chooseBaseline}=await import('./dev-history.mjs')
 const to=args.to??args.commit
 if(!reachable(graph,to)||args.from!=null&&!reachable(graph,args.from))fail('FORBIDDEN')
 const target=graph.nodes.find(n=>n.commit===to)
 const from=args.from??target.parents[0]
 switch(args.op){
  case 'graph':{
   if(args.to==null)return {nodes:graph.nodes,truncated:false}
   const byId=new Map(graph.nodes.map(n=>[n.commit,n]))
   const selected=new Set([to])
   let truncated=false
   for(const field of ['parents','children']){
    let frontier=[to]
    for(let depth=0;depth<2;depth++){
     const next=[]
     for(const id of frontier)for(const neighbor of byId.get(id)[field]){
      if(selected.has(neighbor)||!byId.has(neighbor))continue
      if(selected.size>=200){truncated=true;break}
      selected.add(neighbor);next.push(neighbor)
     }
     frontier=next
    }
   }
   return {nodes:graph.nodes.filter(n=>selected.has(n.commit)),truncated}
  }
  case 'diff':
   if(!reachable(graph,from))fail('BAD_FRAME')
   return treeDiff({graph,from,to})
  case 'evolution':
   if(!from)return {from:null,to,edges:[]}
   if(!reachable(graph,from))fail('FORBIDDEN')
   if(args.path!=null&&(typeof args.path!=='string'||args.path.includes('\0')||args.path.length>8192))fail('BAD_FRAME')
   return evolution({graph,from,to,path:args.path})
  case 'build':{
   // A historical navigation is never added to tracked refs or current jobs.
   const nav=await navigation(entry,to,()=>{},graph)
   return {commit:to,files:nav.summary.syntax+nav.summary.text,summary:nav.summary}
  }
  case 'baseline':{
   const {fingerprint}=await import('./dev-navigation.mjs')
   const version=await fingerprint(),snapshots=[]
   const dirs=new Set(await readdir(join(data,'dev-host','indexes')).catch(()=>[]))
   for(const {commit} of graph.nodes){
    if(commit===to||!dirs.has(basename(navigationDirectory(entry,commit))))continue
    if(await hasNavigation(entry,commit,version))snapshots.push(commit)
   }
   return await chooseBaseline({graph,target:to,snapshots})??null
  }
  default:fail('BAD_FRAME')
 }
}

// Cache only immutable Git bytes. Resolve the permitted tree and path on
// every request, even on a hit. Do not cache authorizations or query results.
const blobCaches=new WeakMap()
async function previewBytes(session,repo,oid){
 let cache=blobCaches.get(session)
 if(!cache){cache={size:0,items:new Map()};blobCaches.set(session,cache)}
 const key=JSON.stringify([repo,oid])
 let bytes=cache.items.get(key)
 if(bytes)cache.items.delete(key)
 else{
  try{bytes=await gitBytes(repo,['cat-file','blob',oid],limit)}
  catch(error){if(error.code==='ERR_CHILD_PROCESS_STDIO_MAXBUFFER')fail('LIMIT');throw error}
  if(cache.items.has(key))return bytes
  cache.size+=bytes.length
 }
 cache.items.set(key,bytes)
 while(cache.size>16*1024*1024||cache.items.size>64){
  const oldest=cache.items.keys().next().value
  cache.size-=cache.items.get(oldest).length
  cache.items.delete(oldest)
 }
 return bytes
}
export async function source(session,op,args){
 session.local??=new Map()
 if(op==='authorize')return authorize(session,args.items,args.remotes)
 if(op==='revoke'){
  if(session.authorizing||!Array.isArray(args.names??[])||!Array.isArray(args.urls??[]))fail('BAD_FRAME')
  session.authorizing=true
  try{
   const next=new Map(session.local)
   for(const name of args.names??[]){next.delete(identity({name}));session.pending.delete(name)}
   for(const url of args.urls??[]){
    if(typeof url!=='string'||!url)fail('BAD_FRAME')
    next.delete('\0remote:'+url)
   }
   await saveGrants(session,next)
   for(const [key,job] of session.jobs??[])if(!next.has(identity(job)))session.jobs.delete(key)
   return true
  }finally{session.authorizing=false}
 }
 if(op==='pick')return pick(session,args.scan===true)
 if(op==='local'){
  if(args.tracked!==undefined){
   const update=(session.tracking??Promise.resolve()).then(()=>activateTracked(session,args.tracked))
   session.tracking=update.catch(()=>{})
   await update
  }
  return [...session.local.values()].map(x=>({...x.item,repoId:x.hash,origin:safeOrigin(x.origin)??undefined}))
 }
 const {path,commit:tip}=args
 const entry=session.local.get(identity(args))
 if(!entry?.item.branches.some(x=>x.commit===tip))fail('FORBIDDEN')
 const dirs=normalizeDirs(entry.item.includeDirs)
 if(path!=null&&dirs.length&&(typeof path!=='string'||!dirs.some(d=>path.startsWith(d+'/'))))fail('FORBIDDEN')
 const repo=op==='history'||op==='changes'||args.compare!=null?await archive(entry):(entry.offline??entry.repo)
 if(op==='changes'||op==='history'||op==='usages'||op==='coverage'||args.compare!=null){
  if(!entry.item.branches.some(ref=>ref.name===args.branch&&ref.commit===tip))fail('FORBIDDEN')
 }
 const commit=args.compare??tip
 if(commit!==tip&&op!=='history'&&op!=='changes'){
  if(!await archivedCommit(entry,tip,commit)||session.local.get(identity(args))!==entry)fail('FORBIDDEN')
 }else if(op==='history'||op==='changes'){
  const graph=await graphFor(entry,tip)
  if(session.local.get(identity(args))!==entry||!reachable(graph,commit))fail('FORBIDDEN')
  if(op==='history'||op==='changes'){
   const result=op==='history'?await historyAction(entry,graph,args):
    await changes({repo,graph,includeDirs:normalizeDirs(entry.item.includeDirs),commit:tip,path,offset:args.offset,compare:args.compare,from:args.from,historyOffset:args.historyOffset})
   if(op==='changes'&&result.history){
    const version=await (await import('./dev-navigation.mjs')).fingerprint()
    const visible=new Set(result.history.map(row=>row.commit))
    visible.add(commit)
    result.published=[];result.navigated=[]
    for(const id of visible){
     if(session.local.get(identity(args))!==entry)fail('FORBIDDEN')
     if(await hasNavigation(entry,id,version))result.navigated.push(id)
     if(await published(entry,args.branch,id).catch(()=>false))result.published.push(id)
    }
   }
   if(session.local.get(identity(args))!==entry)fail('FORBIDDEN')
   return result
  }
 }
 if(!entry.tree||entry.tree.commit!==commit)entry.tree={commit,blobs:await listBlobs(repo,commit,entry.item.includeDirs)}
 const {branch,symbol}=args
 const {blobs}=entry.tree
 const loadNavigation=()=>authorizedNavigation(session,args)
  const loadIndex=async()=>{
   if(!entry.item.branches.some(ref=>ref.name===branch&&ref.commit===tip))return
   const {parent,key,cached}=await indexLocation(entry,branch,commit)
   if(!cached)return
   const receipt=JSON.parse(cached)
   if(receipt.release!==commit||receipt.workspace!=='browser-'+entry.hash.slice(0,16))return
   if(session.projection?.key===key)return session.projection.index
   const index=await projection(join(parent,key,'knowledge'),receipt.workspace,commit)
   if(!index||index.size!==receipt.files||![...index.keys()].every(path=>blobs.has(path)))return
   if(index&&session.local.get(identity(args))===entry)session.projection={key,index}
   return index
  }
 if(op==='usages'||op==='coverage'){
  if(op==='coverage'){
   const origin=safeOrigin(entry.item.url??entry.origin)
   const result=origin?{remote:origin}:{}
   const [index,nav]=await Promise.all([loadIndex().catch(()=>null),loadNavigation().catch(()=>null)])
   if(session.local.get(identity(args))!==entry)fail('FORBIDDEN')
   if(index||nav)Object.assign(result,classify(index,nav,blobs))
   if(index)result.published=commit
   if(nav)result.navigationCommit=commit
   return result
  }
  if(args.anchor){
   const nav=await loadNavigation()
   if(session.local.get(identity(args))!==entry)fail('FORBIDDEN')
   if(!nav)return null
   const {path,line,column,kind}=args.anchor
   const origin=nav.get(path)
   if(!origin||origin.oid!==blobs.get(path))fail('STALE')
   if(!origin.plan)return null
   const same=h=>h.line===line&&h.column===column
   const atHead=origin.plan.heads.some(h=>same(h)&&h.name===symbol)
   const atCall=origin.plan.rows.some(r=>r.calls.some(c=>same(c)&&c.symbol===symbol))
   if(!atHead&&!atCall)fail('STALE')
   // File hints for verification, independent of the text search result limit.
   const paths=[]
   let partial=false
   for(const name of nav.planPaths(symbol)){
    if(name===path||!blobs.has(name))continue
    const record=nav.get(name)
    if(record.oid!==blobs.get(name)){partial=true;continue}
    const plan=record.plan
    if(!plan){partial=true;continue}
    if(record.support==='partial'&&record.items.some(x=>x.name===symbol&&x.kind===kind&&
      !(kind==='call'?plan.rows.some(r=>r.calls.some(c=>c.symbol===symbol&&c.line===x.line&&c.column===x.column)):
      plan.heads.some(h=>h.name===symbol&&h.line===x.line&&h.column===x.column))))partial=true
    if(kind==='call'?plan.rows.some(r=>r.calls.some(c=>!c.target&&c.symbol===symbol)):
        plan.heads.some(h=>h.name===symbol))paths.push(name)
   }
   return {paths,partial}
  }
  const result=await usages({repo,commit,symbol,git,blobs,loadIndex,loadNavigation,cursor:args.cursor})
  if(session.local.get(identity(args))!==entry)fail('FORBIDDEN')
  return result
 }
 if(path===null&&op==='source'){
  if(args.folder===undefined)return {commit,files:[...entry.tree.blobs.keys()]}
  const prefix=args.folder?args.folder+'/':''
  const rows=new Set()
  for(const path of entry.tree.blobs.keys())if(path.startsWith(prefix)){
   const i=path.indexOf('/',prefix.length)
   rows.add(i<0?path:path.slice(0,i+1))
  }
  return {commit,lazy:true,files:[...rows]}
 }
 const oid=entry.tree.blobs.get(path)
 if(!oid)fail('FORBIDDEN')
 const bytes=await previewBytes(session,repo,oid),mime=image(bytes)
 if(session.local.get(identity(args))!==entry)fail('FORBIDDEN')
 if(op==='open-source'){
  const ext=({'x-icon':'ico',jpeg:'jpg',png:'png',webp:'webp',bmp:'bmp',gif:'gif',avif:'avif'})[mime]
  if(!ext&&bytes.includes(0))fail('BINARY')
  const folder=await mkdtemp(join(tmpdir(),'triai-read-'))
  const file=join(folder,basename(path,extname(path)).slice(0,50)+'.'+(ext||'txt'))
  await writeFile(file,bytes,{flag:'wx',mode:0o400})
  setTimeout(()=>rm(folder,{recursive:true,force:true}).catch(()=>{}),600000).unref()
  await run('/usr/bin/open',[file])
  return true
 }
 if(mime)return {path,commit,body:'',image:'data:image/'+mime+';base64,'+bytes.toString('base64')}
 if(bytes.includes(0))fail('BINARY')
 if(op==='source'&&args.preview===true){
  try{return {path,commit,deferred:true,digest:createHash('sha256').update(bytes).digest('hex'),body:new TextDecoder('utf-8',{fatal:true,ignoreBOM:true}).decode(bytes)}}catch{fail('BINARY')}
 }
 const [approved,nav]=await Promise.all([/\.(cj|ets)$/i.test(path)?loadIndex().catch(()=>null):null,loadNavigation().catch(()=>null)])
 const symbols=fileSymbols(approved,path,bytes,nav)
 if(session.local.get(identity(args))!==entry)fail('FORBIDDEN')
 if(op==='source'&&args.symbolsOnly===true)return {path,commit,symbols,digest:createHash('sha256').update(bytes).digest('hex')}
 const record=nav?.get(path)
 const plan=record?.plan&&record.oid===oid&&record.hash===createHash('sha256').update(bytes).digest('hex')?record.plan:undefined
 try{return {path,commit,symbols,plan,body:new TextDecoder('utf-8',{fatal:true,ignoreBOM:true}).decode(bytes)}}catch{fail('BINARY')}
}

// Navigation is keyed independently of the native toolchain. A navigation
// receipt is never accepted by published() or used as a formal role.
function navigationDirectory(entry,commit){
 const key=createHash('sha256').update(JSON.stringify(['navigation/1',entry.hash,commit,...normalizeDirs(entry.item.includeDirs)])).digest('hex')
 return join(data,'dev-host','indexes',key)
}
async function hasOtherSnapshot(entry,commit){
 const own=navigationDirectory(entry,commit)
 for(const id of await readdir(join(data,'dev-host','indexes'))){
  try{
   const path=join(data,'dev-host','indexes',id)
   if(own===path||!/^([a-f0-9]{64})$/.test(id))continue
   const fd=await open(join(path,'navigation.json'),'r')
   const buf=Buffer.alloc(256)
   try{await fd.read(buf,0,buf.length,0)}finally{await fd.close()}
   const other=buf.toString().match(/"commit":"([a-f0-9]{40,64})"/)?.[1]
   if(other&&navigationDirectory(entry,other)===path)return true
  }catch{}
 }
 return false
}
const building=new Map()
async function navigation(entry,commit,progress,graph){
 const dir=navigationDirectory(entry,commit)
 if(building.has(dir))return building.get(dir)
 const task=(async()=>{
  const {loadNavigation,buildNavigation}=await import('./dev-navigation.mjs')
  await mkdir(dir,{recursive:true,mode:0o700})
  if(await realpath(dir)!==dir)fail('STORAGE_UNAVAILABLE')
  const repo=graph?await archive(entry):(entry.offline??entry.repo)
  const blobs=await listBlobs(repo,commit,entry.item.includeDirs)
  const cached=await loadNavigation({dir,commit,blobs}).catch(()=>null)
  if(cached)return cached
  progress('正在建立索引')
  const base=await graphForBuild()
  async function graphForBuild(){
   try{
    // No baseline is possible on the first snapshot. In particular, avoid
    // collecting a multi-million-object repository's full DAG just to find none.
    if(!graph&&!await hasOtherSnapshot(entry,commit))return null
    const dag=graph??await (await import('./dev-history.mjs')).historyGraph({repo,git:scopedGit(git,entry.item.includeDirs),commit,refs:entry.item.branches})
    return await historyAction(entry,dag,{op:'baseline',commit,to:commit})
   }catch{return null}
  }
  const baseline=base?{...base,dir:navigationDirectory(entry,base.commit)}:undefined
  if(blobs.size>4096)return largeNavigation({repo,dir,commit,baseline,progress,blobs,loadNavigation,includeDirs:entry.item.includeDirs})
  return buildNavigation({repo,commit,dir,git:scopedGit(git,entry.item.includeDirs),baseline,progress:({done,total})=>{
    progress('正在建立索引 · '+done+'/'+total)
  }})
 })()
 building.set(dir,task)
 try{return await task}finally{building.delete(dir)}
}

function classify(index,nav,blobs){
 const files=[],navigation=[],skipped=[],text=[],symbols=[],binary=[],failed=[]
 for(const name of blobs.keys()){
  const support=nav?.support?nav.support(name):nav?.get(name)?.support
  if(index?.has(name))files.push(name)
  if(support==='syntax'||support==='text'){
   navigation.push(name)
   if(support==='syntax')symbols.push(name)
   else text.push(name)
  }else{
   if(!index?.has(name))skipped.push(name)
   if(support==='binary')binary.push(name)
   else if(support==='large'||support==='partial')failed.push({path:name,reason:support==='large'?'LIMIT':'PARTIAL'})
  }
 }
 return {files,navigation,skipped,text,symbols,binary,failed,indexed:files.length,navigationCount:navigation.length}
}

export async function buildIndex(session,request,progress){
 const {branch}=request
 const entry=session.local?.get(identity(request))
 const commit=entry?.item.branches.find(x=>x.name===branch)?.commit
 if(!commit)fail('FORBIDDEN')
 if(request.commit&&commit!==request.commit)fail('STALE')
 progress('正在建立索引')
 const nav=await navigation(entry,commit,progress)
 taskSignal()?.throwIfAborted()
 if(session.local.get(identity(request))!==entry)fail('STALE')
 const paths=new Set()
 let formal=false
 for(const [file,record] of nav.metadata?.()??nav){
  if(record.support==='syntax'||record.support==='text')paths.add(file)
  if(/\.(cj|ets)$/i.test(file))formal=true
 }
 const navigationFiles=paths.size
 let receipt
 if(formal&&!process.env.TRIAI_STATE){
  try{receipt=await buildApproved(session,request,progress)}
  catch(error){if(error.message!=='NO_SOURCES')throw error}
 }
 if(session.local.get(identity(request))!==entry)fail('STALE')
 if(receipt){
  if(receipt.release!==commit||receipt.workspace!=='browser-'+entry.hash.slice(0,16)||!Number.isSafeInteger(receipt.files))fail('BUILD')
  // Count the union, including approved files excluded by the navigation budget.
  if(paths.size<nav.size){
   const {parent,key}=await indexLocation(entry,branch,commit)
   const approved=await projection(join(parent,key,'knowledge'),receipt.workspace,commit)
   if(!approved||approved.size!==receipt.files)fail('BUILD')
   for(const name of approved.keys())paths.add(name)
  }
 }
 taskSignal()?.throwIfAborted()
 return {...receipt,release:commit,files:paths.size,approvedFiles:receipt?.files??0,navigationFiles}
}

export function completedJob(result){
 return {status:'done',step:'已完成',files:result.files,
  approvedFiles:result.approvedFiles,navigationFiles:result.navigationFiles}
}

const navigationReads=new WeakMap()
export async function authorizedNavigation(session,request){
 const {branch,commit:tip}=request
 const key=identity(request)
 const entry=session.local.get(key)
 if(!entry?.item.branches.some(ref=>ref.name===branch&&ref.commit===tip))fail('FORBIDDEN')
 const commit=request.compare??tip
 if(commit!==tip&&(!await archivedCommit(entry,tip,commit)||session.local.get(key)!==entry))fail('FORBIDDEN')
 const dir=navigationDirectory(entry,commit)
 if(session.navigation?.dir===dir)return session.navigation.nav
 let reads=navigationReads.get(entry)
 if(!reads){reads=new Map();navigationReads.set(entry,reads)}
 let work=reads.get(dir)
 if(!work){
  work=readNavigation(entry,dir,commit,tip).finally(()=>reads.delete(dir))
  reads.set(dir,work)
 }
 const nav=await work
 if(session.local.get(key)!==entry)fail('STALE')
 if(nav)session.navigation={dir,nav}
 return nav
}

async function readNavigation(entry,dir,commit,tip){
 // A reader must not start another history capture while the writer is indexing.
 if(!await lstat(join(dir,'navigation.json')).then(st=>st.isFile(),()=>false))return
 const blobs=entry.tree?.commit===commit?entry.tree.blobs:await listBlobs(commit===tip?(entry.offline??entry.repo):await archive(entry),commit,entry.item.includeDirs)
 const module=await import('./dev-navigation.mjs')
 return module.loadNavigation({dir,commit,blobs}).catch(()=>undefined)

}

// Resolve the packaged bootstrap from the developer's installation, never from a web request.
async function buildApproved(session,request,progress){
 const {branch}=request
 const entry=session.local?.get(identity(request))
 const name=entry?.item.name
 const commit=entry?.item.branches.find(x=>x.name===branch)?.commit
 if(!commit)fail('FORBIDDEN')
 const {root,grammar,digest,key,parent,cached}=await indexLocation(entry,branch,commit)
 if(cached)return JSON.parse(cached)
 const dir=join(parent,key)
 await mkdir(dir,{mode:0o700})
 try{
  progress('准备仓库副本')
  const checkout=join(dir,'source',name)
  await mkdir(checkout,{recursive:true,mode:0o700})
  await git(checkout,'init','-q','--template=')
  await git(checkout,'fetch','--no-tags','--no-recurse-submodules','--',pathToFileURL(entry.offline??entry.repo).href,commit+':refs/triai/pin')
  await git(checkout,'update-ref','refs/heads/'+branch,commit)
  const info=await lstat(checkout,{bigint:true})
  const profile=join(dir,'profile.json')
  const selection=JSON.stringify({schema:'triai-selection/1',repositories:[{name,path:checkout,branch,commit,...(entry.item.includeDirs?.length?{includeDirs:entry.item.includeDirs}:{}),device:String(info.dev),inode:String(info.ino)}]})
  await writeFile(profile,selection,{mode:0o600,flag:'wx'})
  progress('构建索引')
  const job=run(join(root,'MacOS/triai-bootstrap'),['--profile',profile,'--workspace','browser-'+entry.hash.slice(0,16),'--release',commit,
    '--store',join(dir,'knowledge'),'--grammar',grammar,'--sha256',digest,'--allow',checkout,'--staged','--expect-stdin'],
    {cwd:'/',signal:taskSignal(),env:{PATH:'/usr/bin:/bin',LANG:'C.UTF-8'},timeout:900000})
  job.child.stdin.on('error',()=>{})
  job.child.stdin.end(selection)
  const {stdout}=await job.catch(e=>fail(e.stderr?.match(/triAI bootstrap: ([A-Z_]+)/)?.[1]||'BUILD'))
  const result=JSON.parse(stdout)
  if(result.release!==commit||!Number.isSafeInteger(result.files))fail('BUILD')
  progress('保存索引')
  await writeFile(join(dir,'receipt.json'),stdout,{mode:0o600})

  return result
 }catch(e){await rm(dir,{recursive:true,force:true});throw e}
}

// Only branch pins in the current session’s authorized managed copies are eligible.
async function updateScopes(session,rows){
 if(session.authorizing)fail('BUSY')
 session.authorizing=true
 try{
  const next=new Map(session.local),seen=new Map(),add=[]
  for(const row of rows){
   if(row.includeDirs===undefined)continue
   const key=identity(row),entry=next.get(key)
   if(!entry?.item.branches.some(b=>b.name===row.branch))fail('FORBIDDEN')
   const dirs=normalizeDirs(row.includeDirs),sig=JSON.stringify(dirs)
   if(seen.has(key)&&seen.get(key)!==sig)fail('BAD_FRAME')
   seen.set(key,sig)
   if(JSON.stringify(normalizeDirs(entry.item.includeDirs))===sig)continue
   const item={...entry.item,includeDirs:dirs}
   next.set(key,{...entry,item,tree:undefined})
   for(const ref of item.branches)add.push({name:item.name,url:item.url,branch:ref.name})
  }
  if(add.length){
   await saveGrants(session,next)
   session.navigation=session.projection=undefined
  }
  return add
 }finally{session.authorizing=false}
}
// A separate serial queue preserves offline history without making a
// current-tip index wait for a full pack verification.
export function preserveHistory(session,entry,job){
 session.historyQueue=(session.historyQueue??Promise.resolve()).then(async()=>{
  if(session.local.get(identity(entry.item))!==entry)return
  try{await archive(entry)}
  catch{job.historyError='ARCHIVE_INCOMPLETE'}
 })
}
export async function indexJobs(session,request){
 const jobs=session.jobs??=new Map()
 if(request.action){
  if(request.add||typeof request.id!=='string')fail('BAD_FRAME')
  const row=[...jobs.values(),...(session.plans?.values()??[])].find(j=>j.id===request.id)
  if(!row||!session.local.has(identity(row))&&!session.planTarget?.(row))fail('STALE')
  if(request.noSync&&session.plans?.get(jobKey(row,row.branch))===row)fail('PERMISSION')
  if(request.action==='cancel')cancelTask(row)
  else if(request.action==='retry'&&['failed','cancelled'].includes(row.status)){
   if(session.plans?.get(jobKey(row,row.branch))===row){
    const {sync}=await import('./dev-sync.mjs')
    await sync(session,{op:'run',name:row.name,url:row.url,branch:row.branch,id:row.id})
   }else request={add:[{name:row.name,url:row.url,branch:row.branch}]}
  }else fail('STALE')
 }
 if(request.add){
  if(!Array.isArray(request.add))fail('BAD_FRAME')
  const extra=request.add.some(r=>r.includeDirs!==undefined)?await updateScopes(session,request.add):[]
  for(const row of [...request.add,...extra]){
    const {branch}=row
    const repo=session.local?.get(identity(row))
    const ref=repo?.item.branches.find(x=>x.name===branch)
    if(!ref)continue
    const key=jobKey(repo.item,branch)
    const old=jobs.get(key)
    if(old?.commit===ref.commit&&!['failed','cancelled'].includes(old.status)&&JSON.stringify(old.includeDirs??[])===JSON.stringify(repo.item.includeDirs??[]))continue
    const job={name:repo.item.name,includeDirs:repo.item.includeDirs,...(repo.item.url?{url:repo.item.url}:{}),branch,commit:ref.commit,status:'running',step:'排队中'}
    const execute=startTask(job)
    jobs.set(key,job)
    session.queue=(session.queue??Promise.resolve()).then(async()=>{
      try{
        if(jobs.get(key)!==job)return
        await execute(async progress=>{
        const result=await buildIndex(session,job,progress)
        if(result.release!==job.commit)fail('STALE')
        Object.assign(job,completedJob(result))
        preserveHistory(session,repo,job)
        // Schedule the same immutable batches consumed by the UI and Agent.
        // Keep source navigation available even if evidence production fails.
        if(session.local.get(identity(job))===repo&&repo.item.branches.some(b=>b.name===branch&&b.commit===job.commit)){
          void import('./dev-discover-query.mjs').then(({discoverQuery})=>{
            discoverQuery(session,{repo:job.name,commit:job.commit,limit:1})
          }).catch(()=>{job.evidenceError='INDEX_NOT_READY'})
        }
        })
      }catch(e){Object.assign(job,{status:'failed',step:'索引失败',error:/^[A-Z_]+$/.test(e.message)?e.message:'BUILD'})}
    })
  }
 }
 const syncing=[...(session.plans?.values()??[])].filter(p=>p.id&&p.status!=='done')
 return [...jobs.values(),...syncing.map(({hash,...p})=>({...p,sync:true}))]
}

const grantsDir=join(data,'dev-host','grants')
export async function restoreGrants(session,key){
 session.local=new Map()
 session.pending=new Map()
 session.receipt=join(grantsDir,createHash('sha256').update(key).digest('hex')+'.json')
 const grants=await readFile(session.receipt,'utf8').catch(()=>null)
 if(!grants)return
 for(const {repo,item,hash,origin,available} of JSON.parse(grants)){
  if(basename(repo)!==hash||!/^[0-9a-f]{64}$/.test(hash))continue
  const entry={repo,item,hash,origin,available}
  if(await realpath(repo).catch(()=>null)!==repo){
   try{
    const {openArchive}=await import('./dev-archive.mjs')
    for(const {commit} of item.branches)entry.offline=await openArchive({dir:archiveDir(hash),commit})
    if(!entry.offline)continue
   }catch{continue}
  }
  session.local.set(identity(item),entry)
 }
 // Queue missing navigation in the background. Never wait for index files
 // before returning the restored repository list to the workspace.
 const add=[]
 const {fingerprint}=await import('./dev-navigation.mjs')
 const version=await fingerprint()
 for(const entry of session.local.values()){
  const {item}=entry
  for(const {name:branch,commit} of item.branches){
   // Do not rearchive a published large navigation just to open a tab.
   // Reads validate against the granted tree and checksums as usual.
   if(await hasNavigation(entry,commit,version)){
    const stat=await lstat(join(navigationDirectory(entry,commit),'navigation.json')).catch(()=>null)
    if(session.web){
     const nav=await readNavigation(entry,navigationDirectory(entry,commit),commit,commit).catch(()=>null)
     if(nav){
      session.jobs??=new Map()
      session.jobs.set(jobKey(item,branch),{name:item.name,url:item.url,branch,commit,includeDirs:item.includeDirs,id:item.name+'@'+commit,...completedJob({files:nav.size,navigationFiles:nav.size,approvedFiles:0})})
     }
     continue
    }
    if(stat?.size>1024*1024)continue
   }
   add.push({name:item.name,url:item.url,branch})
  }
 }
 if(add.length&&!session.web)await indexJobs(session,{add})
}
export async function discover(session,source){
 const dir=await realpath(source),name=basename(dir)
 const st=await lstat(join(dir,'.git'),{bigint:true})
 if(!st.isDirectory())fail('BAD_REPOSITORY')
 const hash=createHash('sha256').update(dir).digest('hex')
 if((session.local.has(name)&&session.local.get(name).hash!==hash)||(session.pending.has(name)&&session.pending.get(name).dir!==dir))fail('DUPLICATE')
 const branches=await heads(dir)
 if(branches.length)session.pending.set(name,{dir,branches,dev:st.dev,ino:st.ino})
 return {name,branches}
}
// Tracking can only select refs from this session's previously granted mirrors.
// Pending native picks must always go through explicit authorization.
async function activateTracked(session,tracked){
 if(!Array.isArray(tracked))fail('BAD_FRAME')
 const requests=new Map()
 for(const row of tracked){
  if(typeof row?.name!=='string'||!Array.isArray(row.branches)||row.branches.some(b=>typeof b!=='string'))fail('BAD_FRAME')
  // An ambiguous manifest must not auto-bind two entries by display name.
  const key=identity(row)
  requests.set(key,requests.has(key)?null:new Set(row.branches))
 }
 if(session.authorizing)fail('BUSY')
 session.authorizing=true
 try{
  const next=new Map(session.local)
  let changed=false
  for(const [key,wanted] of requests){
   const entry=next.get(key)
   if(!entry||!wanted)continue
   for(const ref of entry.item.branches)wanted.delete(ref.name)
   if(!wanted.size||entry.available&&!entry.available.some(ref=>wanted.has(ref.name)))continue
   if(await realpath(entry.repo).catch(()=>null)!==entry.repo)continue
   const current=await heads(entry.repo).catch(()=>null)
   if(!current)continue
   // Older grants recorded only active branches. Resolve their own mirror lazily.
   const available=entry.available??current
   const pins=new Map(available.map(ref=>[ref.name,ref.commit]))
   const add=current.filter(ref=>wanted.has(ref.name)&&pins.get(ref.name)===ref.commit)
   if(!add.length)continue
   next.set(key,{...entry,available,item:{...entry.item,branches:[...entry.item.branches,...add]}})
   changed=true
  }
  if(changed)await saveGrants(session,next)
 }finally{session.authorizing=false}
}
async function authorize(session,items=[],remotes=[]){
 if(!Array.isArray(items)||!Array.isArray(remotes)||(!items.length&&!remotes.length)||session.authorizing)fail('BAD_FRAME')
 session.authorizing=true
 try{
  const next=new Map(session.local)
  for(const {name,branch,commit,includeDirs} of items){
   identity({name})
   const pick=session.pending.get(name)
   if(!pick?.branches.some(b=>b.name===branch&&b.commit===commit))fail('STALE')
   const st=await lstat(join(pick.dir,'.git'),{bigint:true})
   if(st.dev!==pick.dev||st.ino!==pick.ino||await realpath(pick.dir)!==pick.dir)fail('STALE')
   const dirs=normalizeDirs(includeDirs===undefined?next.get(name)?.item.includeDirs:includeDirs)
   const prev=next.get(name)?.item.branches??[]
   const row=await capture({local:next},pick.dir)
   if(!row.branches.some(b=>b.name===branch&&b.commit===commit))fail('STALE')
   if(dirs.length)row.includeDirs=dirs
   row.branches=[{name:branch,commit},...prev.filter(x=>x.name!==branch)]
  }
  const seen=new Set()
  for(const row of remotes){
   const {name,url,branches,pins,local=false}=row
   if(!url||!Array.isArray(branches)||!branches.length||typeof local!=='boolean')fail('BAD_FRAME')
   const key=identity(local?{name}:row)
   if(seen.has(key))fail('DUPLICATE')
   seen.add(key)
   const current=next.get(key)
   if(local&&(!current||current.item.url||safeOrigin(current.origin)!==url))fail('FORBIDDEN')
   // PR imports must bind every selected branch to the tip from the review.
   const expected=new Map()
   if(local||pins!==undefined){
    if(!Array.isArray(pins)||pins.length!==branches.length)fail('BAD_FRAME')
    for(const pin of pins){
     if(typeof pin?.name!=='string'||!pin.name||expected.has(pin.name)||
        typeof pin.commit!=='string'||!/^(?:[a-f0-9]{40}|[a-f0-9]{64})$/.test(pin.commit))fail('BAD_FRAME')
     expected.set(pin.name,pin.commit)
    }
    if(new Set(branches).size!==expected.size||branches.some(b=>!expected.has(b)))fail('BAD_FRAME')
   }
   const hash=current?.hash??createHash('sha256').update((session.namespace??'')+key).digest('hex')
   const repo=current?.repo??join(await (session.cacheRoot?.()??base()),hash)
   const fetched=local
    ?await (await import('./dev-sync.mjs')).fetchBranches(session,current,branches)
    :(await clone(url,repo,branches,session)).branches
   if(expected.size&&(fetched.length!==expected.size||fetched.some(ref=>expected.get(ref.name)!==ref.commit)))fail('STALE')
   const previous=current?.item.branches??[]
   const merged=new Map(previous.map(ref=>[ref.name,ref]))
   const available=new Map((current?.available??previous).map(ref=>[ref.name,ref]))
   for(const ref of fetched){merged.set(ref.name,ref);available.set(ref.name,ref)}
   const item={...(local?current.item:{name,url}),branches:[...merged.values()]}
   const dirs=normalizeDirs(row.includeDirs===undefined?current?.item.includeDirs:row.includeDirs)
   if(dirs.length)item.includeDirs=dirs
   else delete item.includeDirs
   next.set(key,{...current,tree:undefined,repo,item,hash,available:[...available.values()]})
  }
  await saveGrants(session,next)
  for(const {name} of items)session.pending.delete(name)
  return true
 }finally{session.authorizing=false}
}

// A commit in Git is not by itself an indexed version. Only mark an
// approved archive for this exact repository, branch and toolchain.
async function published(entry,branch,commit){
 const {parent,key,cached}=await indexLocation(entry,branch,commit)
 if(!cached)return false
 const receipt=JSON.parse(cached)
 if(receipt.workspace!=='browser-'+entry.hash.slice(0,16)||receipt.release!==commit||
    !Number.isSafeInteger(receipt.files)||receipt.files<=0)return false
 const root=join(parent,key,'knowledge')
 const path=join(root,'policy.json')
 if(await realpath(path)!==path)return false
 const meta=await lstat(path)
 if(!meta.isFile()||meta.size>16*1024*1024)return false
 const policy=JSON.parse(await readFile(path,'utf8'))
 const pin=policy.approved?.[commit]
 if(policy.workspace!==receipt.workspace||policy.replay!==false||
    typeof pin!=='string'||!/^[a-f0-9]{64}$/.test(pin))return false
 const object=join(root,'objects',pin)
 if(await realpath(object)!==object)return false
 const stat=await lstat(object)
 if(!stat.isFile()||!stat.size)return false
 const digest=createHash('sha256')
 let length=0
 for await(const bytes of createReadStream(object)){
  if(length===0&&!bytes.toString('utf8',0,128).startsWith('{"schema":"triai/1","release":"'+commit+'"'))return false
  length+=bytes.length
  if(length>stat.size)return false
  digest.update(bytes)
 }
 return length===stat.size&&digest.digest('hex')===pin
}

async function indexLocation(entry,branch,commit){
 if(process.env.TRIAI_STATE)return {}
 const app=process.env.TRIAI_DEV_APP||await readFile(join(data,'dev-host/app-path'),'utf8').catch(()=>'/Applications/triAI.app')
 const root=join(app,'Contents'),grammar=join(root,'Resources/staged')
 const digest=createHash('sha256').update(await readFile(join(grammar,'resources.json'))).digest('hex')
 const key=createHash('sha256').update(JSON.stringify(['pinned',entry.hash,branch,commit,digest,...normalizeDirs(entry.item.includeDirs)])).digest('hex')
 const parent=join(data,'dev-host','indexes')
 await mkdir(parent,{recursive:true,mode:0o700})
 const cached=await readFile(join(parent,key,'receipt.json'),'utf8').catch(()=>null)
 return {root,grammar,digest,key,parent,cached}
}

async function saveGrants(session,next){
  await mkdir(grantsDir,{recursive:true,mode:0o700})
  const tmp=session.receipt+'.'+Date.now()
  await writeFile(tmp,JSON.stringify([...next.values()].map(({repo,item,hash,origin,available})=>({repo,item,hash,origin,available}))),{mode:0o600,flag:'wx'})
  await rename(tmp,session.receipt)
  session.local=next
}

export {identity,jobKey,saveGrants,git,indexLocation,navigationDirectory}
