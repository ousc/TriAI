import {scopedGit} from './dev-scope.mjs'
// Snapshot only the selected, authorized branch releases. No checkout, profile,
// Git configuration, local directory, session identifier or credential store.
import {createHash} from 'node:crypto'
import {open,realpath,readdir} from 'node:fs/promises'
import {constants} from 'node:fs'
import {basename,dirname,extname,join} from 'node:path'
import {pipeline} from 'node:stream/promises'
import {createGzip} from 'node:zlib'
import {git,identity,indexLocation,navigationDirectory} from './dev-source.mjs'
import {fingerprint} from './dev-navigation.mjs'
import {safeOrigin} from './dev-origin.mjs'

const hash=b=>createHash('sha256').update(b).digest('hex')
const digest=/^[a-f0-9]{64}$/
const revision=/^(?:[a-f0-9]{40}|[a-f0-9]{64})$/
const valid=(ok,code='BAD_FRAME')=>{if(!ok)throw Error(code)}
const ready=ok=>valid(ok,'INDEX_NOT_READY')
const json=value=>Buffer.from(JSON.stringify(value,null,2)+'\n')
const positive=n=>Number.isSafeInteger(n)&&n>0

async function bytes(path,max=160*1024*1024){
 ready(await realpath(path)===path)
 const fd=await open(path,constants.O_RDONLY|constants.O_NOFOLLOW|constants.O_NONBLOCK)
 try{
  const st=await fd.stat()
  ready(st.isFile()&&st.size<=max&&(st.size>0||basename(path)===hash('')))
  const data=await fd.readFile()
  ready(data.length===st.size)
  return data
 }finally{await fd.close()}
}

// Only generated ASCII file names are used in the archive. Restrict the
// writer to regular ustar entries, without owner names, links or PAX fields.
function* member(name,data,sums){
 valid(/^[a-zA-Z0-9_.\/-]{1,99}$/.test(name)&&!name.includes('..')&&!name.startsWith('/'))
 const header=Buffer.alloc(512)
 const octal=(offset,size,n)=>header.write(n.toString(8).padStart(size-1,'0'),offset)
 header.write(name)
 octal(100,8,0o600)
 octal(108,8,0)
 octal(116,8,0)
 octal(124,12,data.length)
 octal(136,12,0)
 header.fill(32,148,156)
 header.write('0',156)
 header.write('ustar',257)
 header.write('00',263)
 octal(148,7,header.reduce((a,b)=>a+b,0))
 header[154]=0
 if(sums)sums.push(hash(data)+'  '+name+'\n')
 yield header
 yield data
 if(data.length%512)yield Buffer.alloc(512-data.length%512)
}

function cleanLinks(links,pins){
 valid(Array.isArray(links))
 function endpoint(row){
  valid(row&&typeof row.path==='string'&&row.path.split('/').every(p=>p&&p!=='.'&&p!=='..'&&!/[\\:\p{Cc}]/u.test(p)))
  valid(positive(row.start)&&positive(row.end)&&row.end>=row.start)
  valid(pins.some(p=>p.name===row.repo&&p.commit===row.commit),'STALE')
  const {repo,commit,path,start,end}=row
  const out={repo,commit,path,start,end}
  for(const key of ['digest','excerptDigest'])if(row[key]!=null){
   valid(digest.test(row[key]))
   out[key]=row[key]
  }
  return out
 }
 return links.map(row=>{
  valid(row&&['manual','agent'].includes(row.origin)&&['引用','关联'].includes(row.kind))
  const out={origin:row.origin,kind:row.kind,from:endpoint(row.from),to:endpoint(row.to)}
  if(row.origin==='agent')out.status='candidate'
  if(['codex','claude','builtin'].includes(row.provider))out.provider=row.provider
  if(positive(row.created))out.created=row.created
  if(typeof row.claim==='string')out.claim=row.claim
  if(row.selections!=null){
   valid(Array.isArray(row.selections))
   out.selections=row.selections.map(({from,to})=>{
    valid(Number.isSafeInteger(from)&&from>=0&&positive(to)&&to>from)
    return {from,to}
   })
  }
  return out
 })
}

function select(snapshot,{repositories,pins,links=[]}){
 valid(Array.isArray(repositories)&&repositories.length)
 const rows=[],plans=[],seen=new Set()
 for(const item of repositories){
  valid(item&&Array.isArray(item.branches)&&item.branches.length)
  const key=identity(item),entry=snapshot.get(key)
  valid(entry&&entry.item.name===item.name,'FORBIDDEN')
  valid(!seen.has(key))
  seen.add(key)
  const name=entry.item.name,url=safeOrigin(entry.item.url??entry.origin)
  const branches=[...new Set(item.branches)]
  rows.push({name,url,branches,...(entry.item.includeDirs?.length?{includeDirs:entry.item.includeDirs}:{})})
  for(const branch of branches){
   const ref=entry.item.branches.find(x=>x.name===branch)
   valid(ref&&revision.test(ref.commit),'FORBIDDEN')
   const commit=ref.commit
   if(pins!==undefined)valid(Array.isArray(pins)&&pins.some(p=>p&&identity(p)===key&&p.branch===branch&&p.commit===commit),'STALE')
   plans.push({entry,pin:{name,url,branch,commit,knowledge:null,navigation:null}})
  }
 }
 if(pins!==undefined)valid(pins.length===plans.length,'STALE')
 return {rows,plans,links:cleanLinks(links,plans.map(p=>p.pin))}
}

async function prepare(plan,i,version){
 const {entry,pin}=plan
 const {branch,commit}=pin
 const dir=navigationDirectory(entry,commit)
 const file=join(dir,'navigation.json')
 try{
  const data=JSON.parse(await bytes(file))
  if(data.version===version&&data.commit===commit&&Array.isArray(data.entries)){
   plan.dir=dir
   pin.navigation='navigation-'+i
  }
 }catch(e){if(e.code!=='ENOENT')throw e}
 const location=await indexLocation(entry,branch,commit).catch(e=>{
  if(e.code!=='ENOENT')throw e
 })
 if(!location?.cached)return
 const receipt=JSON.parse(location.cached)
 ready(receipt.release===commit&&receipt.workspace==='browser-'+entry.hash.slice(0,16)&&positive(receipt.files))
 const root=join(location.parent,location.key,'knowledge')
 const policy=JSON.parse(await bytes(join(root,'policy.json'),16*1024*1024))
 ready(policy.workspace===receipt.workspace&&policy.replay===false&&digest.test(policy.approved?.[commit]))
 ready(Object.keys(policy.approved).length===1&&policy.text_search.every(s=>s.release===commit))
 plan.approved={root,receipt,policy}
 pin.knowledge='pins/'+i+'/knowledge'
}

// Same key as dev-navigation.mjs. Verify both the exact Git inventory and
// each blob checksum, including cache entries shared by several releases.
async function* navigation({dir,entry,pin},version,seen,sums){
 const bytesOfIndex=await bytes(join(dir,'navigation.json'))
 const index=JSON.parse(bytesOfIndex)
 ready(index.version===version&&index.commit===pin.commit)
 const files=new Map()
 for(const line of (await scopedGit(git,entry.item.includeDirs)(entry.offline??entry.repo,'ls-tree','-rz',pin.commit)).toString().split('\0')){
  const m=line.match(/^100(?:644|755) blob ([0-9a-f]+)\t([^\x00-\x1f]+)$/)
  if(m)files.set(m[2],m[1])
 }
 ready(index.entries.length===files.size)
 for(const [path,oid,sum] of index.entries){
  ready(revision.test(oid)&&digest.test(sum)&&files.get(path)===oid)
  files.delete(path)
  const ext=extname(path)||basename(path)
  const suffix=ext.toLowerCase()==='.lock'||basename(path).startsWith('.')?basename(path):ext
  const key=hash(JSON.stringify([version,suffix,oid]))
  if(seen.has(key)){ready(seen.get(key)===sum);continue}
  const file='navigation-blobs/'+key+'.json'
  const data=await bytes(join(dirname(dir),file))
  ready(data[64]===10&&data.toString('ascii',0,64)===sum&&hash(data.subarray(65))===sum)
  seen.set(key,sum)
  yield* member(file,data,sums)
 }
 yield* member(pin.navigation+'/navigation.json',bytesOfIndex,sums)
}

async function* formal({approved,pin},sums){
 const {root,receipt,policy}=approved
 const output=pin.knowledge+'/'
 const {files,release,spans,workspace}=receipt
 yield* member(output+'receipt.json',json({files,release,spans,workspace}),sums)
 const {approved:owners,replay,text_search}=policy
 yield* member(output+'policy.json',json({workspace,approved:owners,replay,text_search}),sums)
 for(const name of ['selection.sha256','workspace','catalog.lbug']){
  const data=await bytes(join(root,name),name==='catalog.lbug'?512*1024*1024:1024)
  if(name==='workspace')ready(data.toString().trim()===workspace)
  if(name==='selection.sha256')ready(digest.test(data.toString().trim()))
  yield* member(output+name,data,sums)
 }
 const folder=join(root,'objects')
 const objects=(await readdir(folder)).filter(n=>digest.test(n)).sort()
 ready(objects.includes(owners[release]))
 for(const oid of objects){
  const data=await bytes(join(folder,oid))
  ready(hash(data)===oid)
  if(oid===owners[release])ready(data.toString('utf8',0,128).startsWith('{"schema":"triai/1","release":"'+release+'"'))
  yield* member(output+'objects/'+oid,data,sums)
 }
}

export async function bundle(session,args,res){
 const snapshot=session.local
 const selections=new Map(snapshot)
 const base=session.base?.()??[]
 const revision=JSON.stringify(base)
 for(const item of base){
  const key=identity(item)
  const live=selections.get(key)
  if(!live)selections.set(key,{item,published:true})
  else selections.set(key,{...live,item:{...live.item,branches:[...live.item.branches,...item.branches.filter(b=>!live.item.branches.some(l=>l.name===b.name))]}})
 }
 const {plans,rows,links}=select(selections,args)
 const version=await fingerprint()
 for(const [i,plan] of plans.entries()){
  const {pin}=plan
  const row=base.find(b=>b.url===pin.url&&b.branches.some(r=>r.name===pin.branch&&r.commit===pin.commit))
  if(row){
   plan.publication=row
   pin.knowledge='pins/'+i+'/snapshot'
  }else await prepare(plan,i,version)
 }
 const pins=plans.map(p=>p.pin)
 ready(pins.some(p=>p.knowledge||p.navigation))
 const incomplete=plans.filter(p=>!p.publication&&(!p.pin.knowledge||!p.pin.navigation)).length
 function current(){valid(session.local===snapshot&&JSON.stringify(session.base?.()??[])===revision,'STALE')}
 current()
 async function* archive(){
  const sums=[],seen=new Map()
  yield* member('repositories.json',json({format:'triAI.repositories',version:1,repositories:rows}),sums)
  yield* member('bundle.json',json({format:'triAI.bundle',version:1,pins,incomplete}),sums)
  yield* member('links.json',json(links),sums)
  for(const plan of plans){
   current()
   if(plan.publication){
    const {store,index}=session.publication
    const {name:repo,commit,knowledge}=plan.pin
    const dirs=plan.publication.includeDirs??[]
    const allowed=path=>!dirs.length||dirs.some(d=>path.startsWith(d+'/'))
    const files=(await index.files(repo)).filter(allowed)
    const inventory=[]
    for(const path of files){
     const bytes=await store.bytes({repo,commit,path})
     const id=hash(bytes)
     inventory.push([path,id])
     if(!seen.has(id)){
      yield* member('source/'+id,bytes,sums)
      seen.set(id,true)
     }
    }
    yield* member(knowledge+'/files.json',Buffer.from(JSON.stringify(inventory)),sums)
    const layer=await index.layer(repo)
    if(dirs.length){
     delete layer.hierarchy
     layer.architecture=layer.architecture?.filter(f=>f.evidence.every(e=>allowed(e.file.path))&&(!f.attrs.members||JSON.parse(f.attrs.members).every(allowed)))
     for(const k of Object.keys(layer.texts))if(!allowed(k.slice(repo.length+commit.length+2)))delete layer.texts[k]
    }
    yield* member(knowledge+'/architecture.json',Buffer.from(JSON.stringify(layer)),sums)
   }
   if(plan.approved)yield* formal(plan,sums)
   if(plan.dir)yield* navigation(plan,version,seen,sums)
  }
  if(plans.some(p=>p.publication)){
   const granted=(repo,commit,path)=>plans.some(p=>p.publication&&p.pin.name===repo&&p.pin.commit===commit&&
     (!p.publication.includeDirs?.length||p.publication.includeDirs.some(d=>path.startsWith(d+'/'))))
   const {index}=session.publication
   for(let offset=0;offset<index.count;offset+=1024){
    const edges=(await index.edges(offset,1024)).filter(e=>granted(e.source,e.sourceCommit,e.from)&&granted(e.target,e.targetCommit,e.to))
    if(edges.length)yield* member('relations/'+offset+'.json',Buffer.from(JSON.stringify(edges)),sums)
   }
  }
  current()
  yield* member('checksums.sha256',Buffer.from(sums.join('')))
  yield Buffer.alloc(1024)
 }
 res.setHeader('Content-Type','application/gzip')
 res.setHeader('Content-Disposition','attachment; filename="triAI.tar.gz"')
 res.setHeader('Cache-Control','private, no-store')
 res.setHeader('X-TriAI-Incomplete',String(incomplete))
 await pipeline(archive(),createGzip({level:1}),res)
}
