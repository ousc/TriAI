// Match only the requested commit's regular blobs. A syntax role identifies
// an occurrence, never an overload binding or a runtime edge.
import {createHash,randomUUID} from 'node:crypto'
import {lstat,readFile,realpath} from 'node:fs/promises'
import {join} from 'node:path'
import {fileURLToPath} from 'node:url'

const identifier=/^[$_\p{ID_Start}][$\u200c\u200d\p{ID_Continue}]*$/u
const digest=bytes=>createHash('sha256').update(bytes).digest('hex')
const fail=code=>{throw Error(code)}
const maxResults=500,maxFiles=256,maxBlob=8*1024*1024

async function regular(path,limit){
 const st=await lstat(path)
 if(!st.isFile()||st.size>limit||await realpath(path)!==path)fail('INDEX_NOT_READY')
 return readFile(path)
}

// bootstrap/policy.rs selects identifier spans but does not store the role
// there. Join both object and occurrence IDs against the approved dictionary.
export async function projection(root,workspace,commit){
 const policy=JSON.parse(await regular(join(root,'policy.json'),16*1024*1024))
 const approved=policy.approved?.[commit]
 const search=policy.text_search?.find(row=>row.release===commit)
 if(policy.workspace!==workspace||!/^[a-f0-9]{64}$/.test(approved))return
 const bytes=await regular(join(root,'objects',approved),160*1024*1024)
 if(digest(bytes)!==approved)return
 // This projection is specific to triai/1. Decode only payloads with symbol spans.
 const prefix=bytes.subarray(0,128).toString()
 const marker=Buffer.from(',"dictionary":')
 const start=bytes.indexOf(marker),end=bytes.indexOf(',"objects":',start)
 if(!prefix.startsWith('{"schema":"triai/1","release":"'+commit+'"')||start<0||end<start)return
 const dictionary=JSON.parse(bytes.toString('utf8',start+marker.length,end))
 const keys=new Map(dictionary.map(([id,kind,value])=>[id,{kind,value}]))
 // The file inventory includes files with no selected symbols and files
 // whose parser reported diagnostics. Span counts cannot identify coverage.
 const rowMarker=Buffer.from(',"rows":')
 const rowStart=bytes.indexOf(rowMarker)
 if(rowStart<0||rowStart>=start)return
 const rows=JSON.parse(bytes.toString('utf8',rowStart+rowMarker.length,start))
 const files=new Map(),objects=new Map()
 for(const [table,fields] of rows){
  if(table!=='fileIn')continue
  const [,fileId,pathId,blobId]=fields
  const file=keys.get(fileId),path=keys.get(pathId),blob=keys.get(blobId)
  if(file?.kind!=='file'||path?.kind!=='path'||blob?.kind!=='blob')return
  const [tag,blobKey]=JSON.parse(file.value)
  const [slot,raw]=JSON.parse(tag)
  const [hash]=JSON.parse(blobKey)
  if(blob.value!==blobKey||JSON.parse(path.value)[0]!==tag||slot!==null||
     !Array.isArray(raw)||!raw.every(n=>Number.isInteger(n)&&n>=0&&n<=255)||!/^[0-9a-f]{64}$/.test(hash))return
  const name=new TextDecoder('utf-8',{fatal:true,ignoreBOM:true}).decode(Uint8Array.from(raw))
  if(files.has(tag))return
  files.set(tag,{path:name,hash,roles:new Map()})
 }
 for(const {entity,object,kind,lo,hi} of search?.spans??[]){
  const row=keys.get(entity),blob=keys.get(object)
  if(kind!=='symbol'||row?.kind!=='occurrence'||blob?.kind!=='blob')continue
  const [tag,blobKey,local]=JSON.parse(row.value)
  if(blobKey!==blob.value)continue
  const [file,start,end,role,ordinal]=JSON.parse(local)
  if(file!=='1'||start!==String(lo)||end!==String(hi)||ordinal!=='0'||!['decl','ref'].includes(role))continue
  const record=files.get(tag)
  if(!record||record.hash!==JSON.parse(blobKey)[0])continue
  if(!Number.isSafeInteger(lo)||!Number.isSafeInteger(hi)||lo<0||hi<=lo)continue
  record.roles.set(lo,{end:hi,kind:role==='decl'?'declaration':'call'})
  if(!objects.has(object))objects.set(object,new Set())
  objects.get(object).add(record)
 }
 const index=new Map([...files.values()].map(file=>[file.path,file]))
 const names=new Map()
 if(objects.size){
  // Walk the compact [numeric id, base64] array without retaining the sources.
  let pos=end+Buffer.byteLength(',"objects":[')
  while(objects.size&&bytes[pos]===91){
   const comma=bytes.indexOf(',',pos+1)
   if(comma<0||comma-pos>18||bytes[comma+1]!==34)break
   const id=Number(bytes.toString('ascii',pos+1,comma))
   const close=bytes.indexOf(34,comma+2)
   if(close<0||bytes[close+1]!==93)break
   const records=objects.get(id)
   if(records){
    objects.delete(id)
    const blob=Buffer.from(bytes.toString('ascii',comma+2,close),'base64')
    const hash=digest(blob)
    for(const file of records){
     if(hash!==file.hash)continue
     for(const {line,column,symbol,kind,text} of located(file,blob)){
      if(!names.has(symbol))names.set(symbol,[])
      const hits=names.get(symbol)
      hits.push({path:file.path,line,column,kind,text,indexed:true,provenance:"archive"})
     }
    }
   }
   pos=close+3
  }
 }
 postings.set(index,names)
 return index
}

const postings=new WeakMap()

// Input spans use bytes. Walk them once in source order, counting UTF-16
// code units between successive span starts. Decode each source row only once.
function* located(record,bytes){
 let line=1,start=0,cursor=0,column=1,end=bytes.indexOf(10),text
 for(const [lo,role] of [...record.roles].sort(([a],[b])=>a-b)){
  if(!Number.isSafeInteger(lo)||lo<0||!Number.isSafeInteger(role.end)||
     role.end<=lo||role.end>bytes.length||role.end-lo>1024)continue
  const symbol=bytes.toString('utf8',lo,role.end)
  if(!identifier.test(symbol)||symbol.length>256)continue
  while(end>=0&&end<lo){
   line++
   start=cursor=end+1
   column=1
   text=undefined
   end=bytes.indexOf(10,start)
  }
  column+=bytes.toString('utf8',cursor,lo).length
  cursor=lo
  const stop=end<0?bytes.length:end
  // Do not lose the exact anchor for generated code with very long lines.
  if(text===undefined)text=stop-start>8192?'':bytes.toString('utf8',start,stop).replace(/\r$/,'')
  yield {line,column,symbol,kind:role.kind,text:text.length<=2048&&text?text:symbol}
 }
}

export function fileSymbols(index,path,bytes,navigation){
 const record=index?.get(path),file=navigation?.get(path)
 if(!record&&!file)return []
 const hash=digest(bytes),blob=Buffer.isBuffer(bytes)?bytes:Buffer.from(bytes)
 const out=record?.hash===hash?Array.from(located(record,blob),({line,column,symbol,kind})=>({line,column,symbol,kind,indexed:true,provenance:'archive'})):[]
 if(file?.hash===hash){
  const seen=new Set(out.map(hit=>hit.line+':'+hit.column))
  for(const {line,column,name,kind,provenance} of file.items){
   if(kind==='occurrence'||seen.has(line+':'+column))continue
   out.push({line,column,symbol:name,kind,indexed:false,provenance})
  }
 }
 return out
}

// Vite resolves the same TypeScript module graph as the source viewer. Only
// this fixed application module is loaded. Git blobs remain plain input text.
let syntax
export async function sharedSyntax(){
 if(!syntax){
  syntax=import('vite').then(({runnerImport})=>runnerImport(
   fileURLToPath(new URL('../src/pages/documents/sourceTargets.ts',import.meta.url))
  )).then(({module})=>{
    if(typeof module.isSourcePath!=='function'||typeof module.symbolOccurrences!=='function')fail('PARSER_UNAVAILABLE')
    return module
  }).catch(error=>{syntax=undefined;throw error})
 }
 return syntax
}

// Keep a bounded number of active scans on the authorized snapshot. A cursor
// cannot be replayed after switching commits, symbols or navigation snapshots.
const scans=new WeakMap()
const batch=Symbol("batch")
async function page(nav,symbol,commit,cursor,start){
 let active=scans.get(nav)
 if(!active)scans.set(nav,active=new Map())
 const scan=cursor===undefined?{symbol,commit,iterator:start()}:active.get(cursor)
 if(!scan||scan.symbol!==symbol||scan.commit!==commit)fail('STALE')
 active.delete(cursor)
 const items=[]
 while(items.length<maxResults){
  const hit=scan.pending??await scan.iterator.next()
  scan.pending=undefined
  if(hit.done)return {items,truncated:hit.value}
  if(hit.value===batch)break
  items.push(hit.value)
 }
 if(items.length===maxResults){
  scan.pending=await scan.iterator.next()
  if(scan.pending.done)return {items,truncated:scan.pending.value}
  if(scan.pending.value===batch)scan.pending=undefined
 }
 const next=randomUUID()
 if(active.size>=8){
  const key=active.keys().next().value
  await active.get(key).iterator.return()
  active.delete(key)
 }
 active.set(next,scan)
 return {items,next,truncated:false}
}

export async function usages({repo,commit,symbol,git,blobs,loadIndex,loadNavigation,cursor}){
 if(typeof symbol!=='string'||symbol.length>256||!identifier.test(symbol))fail('BAD_FRAME')
 const index=await loadIndex().catch(()=>null)
 // All exact results already carry their archived file, role and position.
 // Git is consulted only for supplemental, explicitly unindexed candidates.
 const exact=(postings.get(index)?.get(symbol)??[]).filter(hit=>blobs.has(hit.path))
 const occupied=new Map()
 for(const hit of exact){
  if(!occupied.has(hit.path))occupied.set(hit.path,new Set())
  occupied.get(hit.path).add(hit.line+':'+hit.column)
 }
 const nav=await loadNavigation?.().catch(()=>null)
 if(nav?.postings)return page(nav,symbol,commit,cursor,function*(){
  yield* exact
  let incomplete=false
  for(const [path,i] of nav.postings.get(symbol)??[]){
   if(!blobs.has(path))continue
   const file=nav.get(path)
   if(file?.oid!==blobs.get(path)){incomplete=true;continue}
   const {line,column,kind,provenance}=file.items[i]
   if(occupied.get(path)?.has(line+':'+column))continue
   yield {path,line,column,kind,provenance,text:file.lines[line-1]||symbol,indexed:false}
  }
  return incomplete
 })
 return page(blobs,symbol,commit,cursor,async function*(){
  yield* exact
  let truncated=false
  const raw=await git(repo,'grep','-I','-l','-z','-F','--no-textconv','--no-color','-e',symbol,commit,'--')
   .catch(e=>{if(e.code===1)return Buffer.alloc(0);if(!exact.length)throw e;truncated=true;return Buffer.alloc(0)})
  if(!raw.length)return truncated
  let parser
  try{parser=await sharedSyntax()}catch(error){
   if(!exact.length)throw error
   return true
  }
  const candidates=raw.toString().split('\0').filter(row=>row.startsWith(commit+':')).map(row=>row.slice(commit.length+1))
   .filter(path=>parser.isSourcePath(path)&&blobs.has(path)&&path.length<=4096&&!path.split('/').some(p=>!p||p==='.'||p==='..'||/[\\\p{Cc}\ufffd]/u.test(p)))
  // Give archived hits the file, byte and result budgets before text matches.
  if(index)candidates.sort((a,b)=>Number(index.has(b))-Number(index.has(a)))
  const paths=[...new Set(candidates)]
  let count=0
  let remaining=32*1024*1024
  for(const path of paths){
   if(count>=maxFiles||remaining<maxBlob){
    yield batch
    remaining=32*1024*1024
    count=0
   }
   count++
   const oid=blobs.get(path)
   if(!oid){truncated=true;continue}
   let bytes
   try{
    const size=Number(await git(repo,'cat-file','-s',oid))
    if(size>maxBlob||size>remaining){truncated=true;continue}
    remaining-=size
    bytes=await git(repo,'cat-file','blob',oid)
   }catch{truncated=true;continue}
   const seen=occupied.get(path)
   let source
   try{source=new TextDecoder('utf-8',{fatal:true,ignoreBOM:true}).decode(bytes)}catch{continue}
   const status={truncated:false}
   let hits
   try{hits=parser.symbolOccurrences(path,source,status)}
   catch{truncated=true;continue}
   if(status.truncated)truncated=true
   let row=1,start=0,end=source.indexOf('\n')
   for(const {name,line,column,kind} of hits){
    if(name!==symbol||seen?.has(line+':'+column))continue
    while(end!==-1&&row<line){
     start=end+1;row++;end=source.indexOf('\n',start)
    }
    const stop=end===-1?source.length:end
    const offset=start+column-1
    if(row!==line||offset<start||offset+name.length>stop||!source.startsWith(name,offset)){
     truncated=true;continue
    }
    const text=stop-start>2048?symbol:source.slice(start,stop).replace(/\r$/,'')
    yield {path,line,column,kind,text,indexed:false,provenance:'syntax'}
   }
  }
  return truncated
 })
}
