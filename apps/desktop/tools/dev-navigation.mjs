// Disposable, commit-bound navigation. These roles never enter the approved archive.
import {createHash,randomUUID} from 'node:crypto'
import {mkdir,readFile,rename,realpath,lstat,unlink,writeFile} from 'node:fs/promises'
import {dirname,extname,join,basename} from 'node:path'
import {fileURLToPath} from 'node:url'
import {sharedSyntax} from './dev-usages.mjs'

const digest=b=>createHash('sha256').update(b).digest('hex')
const objectId=/^(?:[a-f0-9]{40}|[a-f0-9]{64})$/
// The pinned WASM versions live in package.json. A rule or grammar change
// invalidates derived roles, even when a commit and all its blobs are unchanged.
const inputs=['../src/pages/documents/grammars/tree-sitter-ql.wasm','../package.json','./dev-navigation.mjs','./dev-ffi.mjs','./dev-ipc.mjs',
 ...['callPlan','callBinding','bodyGraph','treeBodies','usageBody','interfaceBinding','importBinding','cppBranches','cppNormalize','grammarMap','grammarSymbols','sourceTokens','sourceTargets','outline','parseSymbols'].map(file=>'../src/pages/documents/'+file+'.ts')]
const local=name=>new URL(name,import.meta.url)
export async function fingerprint(){
 const hashes=await Promise.all(inputs.map(file=>readFile(local(file)).then(bytes=>file==='./dev-navigation.mjs'?extractorVersion(bytes):digest(bytes)).catch(e=>{
  if(e.code==='ENOENT')return 'missing'
  throw e
 })))
 return digest(JSON.stringify(hashes))
}
const maxSize=8*1024*1024
const requireValid=ok=>{if(!ok)throw Error('INDEX_NOT_READY')}
const cacheDirectory=dir=>join(dirname(dir),'navigation-blobs')
const extension=path=>extname(path)||basename(path)
const cacheKey=(path,oid,version)=>{
 const ext=extension(path)
 const suffix=ext.toLowerCase()==='.lock'||basename(path).startsWith('.')?basename(path):ext
 return digest(JSON.stringify([version,suffix,oid]))
}
const decoder=new TextDecoder('utf8',{fatal:true,ignoreBOM:true})

async function atomic(path,data){
 const tmp=path+'.'+randomUUID()
 try{
  await writeFile(tmp,data,{mode:0o600,flag:'wx'})
  await rename(tmp,path)
 }finally{await unlink(tmp).catch(()=>{})}
}
async function checkedFile(path){
 const st=await lstat(path)
 requireValid(st.isFile()&&st.size<=160*1024*1024&&await realpath(path)===path)
 return readFile(path)
}
async function readBlob(cache,path,oid,version,expected){
 const bytes=await checkedFile(join(cache,cacheKey(path,oid,version)+'.json'))
 const sum=bytes.toString('ascii',0,64),payload=bytes.subarray(65)
 requireValid((!expected||sum===expected)&&sum===digest(payload))
 const record=JSON.parse(payload.toString())
 requireValid(record.oid===oid&&record.key===cacheKey(path,oid,version)&&Array.isArray(record.items)&&record.lines&&typeof record.lines==='object')
 return {record,sum}
}

async function parsers(){
 const [{runnerImport},syntax]=await Promise.all([import('vite'),sharedSyntax()])
 const load=async name=>(await runnerImport(fileURLToPath(local('../src/pages/documents/'+name+'.ts')))).module
 const module=name=>import(local(name).href).catch(e=>{
  if(e.code==='ERR_MODULE_NOT_FOUND')return {}
  throw e
 })
 const [{parseSymbols},{sourceTokens},{extractIPC},{extractFFI}]=await Promise.all([
  load('parseSymbols').catch(()=>({})),load('sourceTokens'),module('./dev-ipc.mjs'),module('./dev-ffi.mjs')
 ])
 const {callPlan}=await load('callPlan')
 return {syntax,parseSymbols,sourceTokens,extractIPC,extractFFI,callPlan}
}

function words(lines,status){
 const items=[]
 for(let i=0;i<lines.length;i++){
  for(const match of lines[i].matchAll(/[$_\p{ID_Start}][$\u200c\u200d\p{ID_Continue}]*/gu)){
   if(match[0].length>256)continue
   if(items.length>=200000){status.truncated=true;return items}
   items.push({name:match[0],line:i+1,column:match.index+1,kind:'occurrence'})
  }
 }
 return items
}

async function extract(file,git,repo,tools,version){
 const {path,oid,size}=file
 const record={oid,key:cacheKey(path,oid,version),language:extension(path).replace(/^\./,''),support:'large',items:[],lines:{},ipc:[],ffi:[]}
 if(size>maxSize)return record
 const bytes=await git(repo,'cat-file','blob',oid)
 requireValid(bytes.length===size&&createHash(oid.length===40?'sha1':'sha256').update('blob '+size+'\0').update(bytes).digest('hex')===oid)
 record.hash=digest(bytes)
 record.support='binary'
 if(bytes.includes(0))return record
 let body
 try{body=decoder.decode(bytes)}catch{return record}
 const lines=body.split('\n').map(row=>row.replace(/\r$/,''))
 const seen=new Set()
 function include(items,provenance){
  for(const {name,line,column,kind,typeUse} of items){
   if(!name||name.length>256||!Number.isSafeInteger(line)||!Number.isSafeInteger(column)||column<1||
      !lines[line-1]?.startsWith(name,column-1))continue
   const position=line+':'+column
   if(seen.has(position))continue
   seen.add(position)
   record.items.push({name,line,column,kind,provenance,...(typeUse?{typeUse:true}:{})})
  }
 }
 const status={truncated:false}
 let parsed
 try{parsed=await tools.parseSymbols?.(path,body,true)}catch{status.truncated=true}
 if(parsed){
  record.language=parsed.grammar
  include(parsed.items,'tree-sitter')
  if(parsed.partial)status.truncated=true
 }
 const supported=tools.syntax.isSourcePath(path)
 if(parsed||supported){
   try{record.plan=await tools.callPlan({name:path,md:body,digest:record.hash},parsed?.rows)}
   catch{status.truncated=true}
 }
 if((!parsed||parsed.partial)&&supported){
  const fallback={truncated:false}
  try{include(tools.syntax.symbolOccurrences(path,body,fallback),'syntax')}catch{fallback.truncated=true}
  if(fallback.truncated)status.truncated=true
 }
 if(!parsed&&!supported)include(words(lines,status),'text')
 record.items.sort((a,b)=>a.line-b.line||a.column-b.column)
 for(const {line} of record.items){
  if(lines[line-1].length<=2048)record.lines[line-1]=lines[line-1]
 }
 try{record.ffi=await tools.extractFFI(path,body,record.items)}catch{status.truncated=true}
 try{record.ipc=await tools.extractIPC(path,body,record.items,tools.sourceTokens)}catch{status.truncated=true}
 record.support=status.truncated?'partial':parsed||supported?'syntax':'text'
 return record
}

function assemble(rows,reused){
 const map=new Map(rows)
 requireValid(rows.length===map.size)
 map.summary={files:map.size,syntax:0,text:0,binary:0,large:0,partial:0,reused}
 map.postings=new Map()
 // Plans also contain sites omitted from the general symbol list.
 const plans=new Map()
 map.planPaths=name=>plans.get(name)??[]
 // Source declarations and calls take priority over free text under the result limit.
 for(const [path,record] of rows){
  requireValid(['syntax','text','binary','large','partial'].includes(record.support))
  map.summary[record.support]++
  if(record.plan){
   const names=new Set(record.plan.heads.map(h=>h.name))
   for(const row of record.plan.rows)for(const call of row.calls)if(!call.target)names.add(call.symbol)
   for(const item of record.items)if(record.support==='partial'||item.kind==='declaration')names.add(item.name)
   for(const name of names){
    if(!plans.has(name))plans.set(name,[])
    plans.get(name).push(path)
   }
  }else if(record.support==='partial'||record.support==='syntax'){
   for(const name of new Set(record.items.map(x=>x.name))){
    if(!plans.has(name))plans.set(name,[])
    plans.get(name).push(path)
   }
  }
 }
 for(const text of [false,true])for(const [path,record] of rows){
  if((record.support==='text')!==text)continue
  record.items.forEach(({name},i)=>{
   let hits=map.postings.get(name)
   if(!hits)map.postings.set(name,hits=[])
   hits.push([path,i])
  })
 }
 return map
}
async function parallel(files,fn){
 let next=0
 const out=new Array(files.length)
 const jobs=Array.from({length:Math.min(files.length,6)},async()=>{
  while(next<files.length){
   const i=next++
   out[i]=await fn(files[i])
  }
 })
 const failure=(await Promise.allSettled(jobs)).find(job=>job.status==='rejected')
 if(failure)throw failure.reason
 return out
}

async function recoveryVersion(version){
 const src=await readFile(local('../src/pages/documents/recoverCpp.ts'))
 const implementation=(await readFile(local('./dev-navigation.mjs'),'utf8')).split('\nasync function recoveryVersion(').at(-1).split('\nexport async function buildNavigation(')[0]
 return digest(version+digest(src)+implementation)
}
async function recoverRecord(file,read,repo,tools,version){
 const bytes=await read()
 const body=decoder.decode(bytes)
 if(body.length>2_000_000)return
 const {recoverCpp}=tools
 const normalized=recoverCpp(file.path,body)
 if(normalized===body||body.length!==normalized.length||Buffer.byteLength(normalized)!==bytes.length)return
 const path=/\.h$/i.test(file.path)?file.path+'pp':file.path
 const parsed=await tools.parseSymbols(path,normalized,true)
 if(!parsed||parsed.partial)return
 // Only use source spans that survive projection to the unmodified Git blob.
 const lines=body.split('\n')
 const live=(name,line,column)=>lines[line-1]?.startsWith(name,column-1)
 const rows=parsed.rows?.filter(r=>live(r.head.name,r.head.line,r.head.column))
   .map(r=>({...r,calls:r.calls.filter(c=>live(c.symbol,c.line,c.column))}))
 const record=await extract(file,()=>bytes,repo,{...tools,parseSymbols:()=>({...parsed,rows})},version)
 if(record.support==='syntax')return record
}

export async function buildNavigation({repo,commit,dir,git,progress,baseline}){
 requireValid(objectId.test(commit))
 await mkdir(dir,{recursive:true,mode:0o700})
 dir=await realpath(dir)
 const cache=cacheDirectory(dir)
 await mkdir(cache,{recursive:true,mode:0o700})
 requireValid(await realpath(cache)===cache)
 const version=await fingerprint()
 const files=[]
 for(const row of (await git(repo,'ls-tree','-rlz','--full-tree',commit,'--')).toString().split('\0')){
  const match=/^100(?:644|755) blob ([a-f0-9]+) +(\d+)\t([^\x00-\x1f]+)$/.exec(row)
  if(match)files.push({path:match[3],oid:match[1],size:Number(match[2])})
 }
 // Replay only a validated tree-to-tree delta. A missing, corrupted or
 // incompatible checkpoint loses the optimization, never the target state.
 let prior
 if(baseline?.diff?.to===commit && baseline.diff.from===baseline.commit){
  try{
   const snapshot=await loadNavigation({dir:baseline.dir,commit:baseline.commit})
   const replay=new Map(Array.from(snapshot.metadata?.()??snapshot,([path,item])=>[path,item.oid]))
   for(const {path,oldMode,newMode,oldOid,newOid} of baseline.diff.files){
    if(/^100(644|755)$/.test(oldMode))requireValid(replay.get(path)===oldOid)
    replay.delete(path)
    if(/^100(644|755)$/.test(newMode))replay.set(path,newOid)
   }
   requireValid(replay.size===files.length&&files.every(f=>replay.get(f.path)===f.oid))
   prior=snapshot
  }catch{prior=undefined}
 }
 const recovery=await recoveryVersion(version)
 let tools,fixes
 let done=0,reused=0
 const disk=files.length>4096?await import('./dev-navigation-disk.mjs'):null
 const writer=await disk?.diskWriter(dir),reader=disk?.batchReader(repo)
 try{
 const rows=await parallel(files.keys().toArray(),async i=>{
  const file=files[i]
  const {path,oid}=file
  const old=writer?null:prior?.get(path)
  let saved=old?.oid===oid && old.key===cacheKey(path,oid,version)
   ? {record:old,sum:digest(JSON.stringify(old))}
   : await readBlob(cache,path,oid,version).catch(()=>null)
  if(saved)reused++
  else{
   const record=await extract(file,reader?()=>reader.read(file):git,repo,await (tools??=parsers()),version)
   const payload=JSON.stringify(record),sum=digest(payload)
   await atomic(join(cache,record.key+'.json'),sum+'\n'+payload)
   saved={record,sum}
  }
  let fixed=false
  if(saved.record.support==='partial'&&/\.(c|cc|cxx|cpp|hpp|h|hh|hxx|ipp|cu)$/i.test(path)){
   let repaired=await readBlob(cache,path,oid,recovery).catch(()=>null)
   if(!repaired){
    const api=await (tools??=parsers())
    fixes??=import('vite').then(({runnerImport})=>runnerImport(fileURLToPath(local('../src/pages/documents/recoverCpp.ts')))).then(m=>m.module)
    const read=()=>reader?reader.read(file):git(repo,'cat-file','blob',oid)
    const record=await recoverRecord(file,read,repo,{...api,...await fixes},recovery).catch(()=>null)
    if(record){
     const payload=JSON.stringify(record),sum=digest(payload)
     await atomic(join(cache,record.key+'.json'),sum+'\n'+payload)
     repaired={record,sum}
    }
   }
   if(repaired){saved=repaired;fixed=true}
  }
  progress?.({done:++done,total:files.length,path})
  if(writer)return [[path,oid,saved.sum,fixed],writer.add(i,saved.record)]
  return [path,saved.record,saved.sum]
 })
 if(writer){
  const entries=rows.map(r=>r[0]),meta=rows.map(r=>r[1])
  const data={version,recovery,commit,entries,meta,reused,baseline:prior?baseline.commit:undefined}
  await writer.finish(digest(JSON.stringify([entries,meta])))
  const view=disk.diskView(dir,cache,data,cacheKey)
  await atomic(join(dir,'navigation.json'),JSON.stringify(data))
  return view
 }
 const index=assemble(rows,reused)
 if(prior)index.baseline=baseline.commit
 const entries=rows.map(([path,record,sum])=>[path,record.oid,sum,record.key===cacheKey(path,record.oid,recovery)])
 await atomic(join(dir,'navigation.json'),JSON.stringify({version,recovery,commit,entries,reused,baseline:index.baseline}))
 return index
 }catch(error){await writer?.abort();throw error}finally{reader?.close()}
}

export async function loadNavigation({dir,commit,blobs}){
 dir=await realpath(dir)
 const version=await fingerprint()
 const data=JSON.parse(await checkedFile(join(dir,'navigation.json')))
 requireValid(data.version===version&&objectId.test(commit)&&data.commit===commit&&Array.isArray(data.entries)&&(!blobs||data.entries.length===blobs.size))
 const cache=cacheDirectory(dir)
 if(data.recovery)requireValid(data.recovery===await recoveryVersion(version))
 if(data.meta){
  requireValid(data.meta.length===data.entries.length)
  for(const [path,oid,sum] of data.entries)requireValid(typeof path==='string'&&objectId.test(oid)&&/^[a-f0-9]{64}$/.test(sum)&&(!blobs||blobs.get(path)===oid))
  const disk=await import('./dev-navigation-disk.mjs')
  return disk.diskView(dir,cache,data,cacheKey)
 }
 requireValid(data.entries.length<=4096)
 const rows=await parallel(data.entries,async([path,oid,sum,fixed])=>{
  requireValid(typeof path==='string'&&objectId.test(oid)&&/^[a-f0-9]{64}$/.test(sum)&&(!blobs||blobs.get(path)===oid))
  return [path,(await readBlob(cache,path,oid,fixed?data.recovery:version,sum)).record]
 })
 const index=assemble(rows,data.reused)
 if(data.baseline)index.baseline=data.baseline
 return index
}

// The storage layout changed without changing the per-blob extractor. Preserve
// the existing content address for this exact parser revision. Changes to any
// extraction code or parser dependency invalidate cached records.
function extractorVersion(bytes){
 const source=bytes.toString().split('\nfunction assemble(')[0]+'\n'
 const hash=digest(source)
 return hash==='2828fb9fdbe65ca2584c8445ccbc7a239ad67aed13b01a5e69f01e76de2d04fd'
  ?'fa8f7563b91d4f59a09826f44835a60b2223674ac66b349c558c267ab0e3dd90':hash
}
