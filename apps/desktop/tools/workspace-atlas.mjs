// Read-only public atlas. Cache the validated publication, never a visitor's
// grants, response or cursor. The host supplies the path and catalog.
import {createHash} from 'node:crypto'
import {openAsBlob} from 'node:fs'
import {stat} from 'node:fs/promises'
import {decodeKnowledge} from '../src/pages/architecture/knowledge.ts'
import * as syntax from '../src/pages/documents/sourceTargets.ts'

const fail=code=>{throw Error(code)}
const hash=value=>createHash('sha256').update(JSON.stringify(value)).digest('hex')
const positive=n=>Number.isSafeInteger(n)&&n>0
const key=(repo,path)=>repo+'/'+path
const files=new WeakMap(),indices=new WeakMap(),current=new WeakMap()
let publication
async function decode(file){
 const data=await decodeKnowledge(await openAsBlob(file))
 for(const pin of data.repositories)files.set(pin,new Set(pin.files))
 const byPath=new Map()
 for(const link of data.links){
  for(const id of new Set([key(link.source,link.from),key(link.target,link.to)])){
   if(!byPath.has(id))byPath.set(id,[])
   byPath.get(id).push(link)
  }
 }
 indices.set(data,byPath)
 const all=new Map(data.repositories.map(r=>[r.repo,{...r,paths:files.get(r)}]))
 current.set(data,data.links.filter(e=>visible(all,e)))
 return data
}
export async function load(file){
 const st=await stat(file,{bigint:true})
 const id=[file,st.dev,st.ino,st.size,st.mtimeNs,st.ctimeNs].join('\0')
 if(id!==publication?.id){
  const data=decode(file)
  publication={id,data}
  data.catch(()=>{if(publication?.data===data)publication=undefined})
 }
 return publication.data
}
function scope(data,repositories,pins,authorized){
 if(pins!=null&&!Array.isArray(pins))fail('BAD_FRAME')
 const grants=new Map()
 for(const row of repositories){
  if(row.shared!==true)continue
  const request=pins?.find(p=>p.name===row.name)
  if(pins&&!request)continue
  if(grants.has(row.name))fail('AMBIGUOUS')
  const r=data.repositories.find(r=>r.repo===row.name)
  const branch=row.branches.find(b=>b.commit===r?.commit&&(!request||b.name===request.branch&&b.commit===request.commit))
  if(!branch||!r||request?.url!=null&&row.url!==request.url)continue
  const approved=authorized?.(r.repo)
  if(authorized&&!approved)fail('FORBIDDEN')
  const paths=approved||row.includeDirs?.length?r.files.filter(p=>
   (!approved||approved.has(p))&&(!row.includeDirs?.length||row.includeDirs.some(d=>p.startsWith(d+'/')))):r.files
  grants.set(row.name,{...r,url:row.url,repoId:row.repoId,branch:branch.name,files:paths,
   paths:paths.length===r.files.length?files.get(r):new Set(paths),scoped:paths.length!==r.files.length})
 }
 if(!grants.size||pins&&grants.size!==pins.length)fail('FORBIDDEN')
 return grants
}
function focus(grants,a){
 const pin=grants.get(a.repo??a.name)
 if(!pin||pin.commit!==a.commit||a.url!=null&&a.url!==pin.url||a.branch!=null&&a.branch!==pin.branch||
   a.repoId!=null&&a.repoId!==pin.repoId||a.path!=null&&!pin.paths.has(a.path))fail('FORBIDDEN')
 return pin
}
function endpoint(grants,e,from){
 const {repo,commit,url,repoId,branch}=grants.get(from?e.source:e.target)
 const start=from?e.line:e.endLine
 return {repo,commit,url,repoId,branch,path:from?e.from:e.to,start,
  end:(from?e.sourceLastLine:e.targetLastLine)??start,excerpt:(from?e.text:e.targetText).slice(0,500)}
}
function visible(grants,e){
 const a=grants.get(e.source),b=grants.get(e.target)
 return a&&b&&a.commit===e.sourceCommit&&b.commit===e.targetCommit&&a.paths.has(e.from)&&b.paths.has(e.to)
}
function project(data,pin){
 if(pin.scoped)return {}
 const {repo,commit}=pin
 const texts=Object.create(null)
 for(const path of pin.files){
  const id=[repo,commit,path].join('/')
  if(typeof data.texts[id]==='string')texts[id]=data.texts[id]
 }
 const architecture=data.architecture?.filter(f=>f.repo===repo)
 const hierarchy=data.hierarchy?.filter(h=>h.repo===repo&&h.commit===commit)
 return {architecture,hierarchy:hierarchy?.length?hierarchy:undefined,texts}
}
function related(edges,grants,pin){
 const links=[]
 let partial=false
 for(const e of edges){
  if(e.source===e.target)continue
  // Guesses are shown by discover with their explicit status. The related
  // strip has no such distinction, so it receives confirmed references only.
  if(e.status!=='verified')continue
  if(links.length>=100){partial=true;break}
  const outgoing=e.source===pin.repo
  const dest=endpoint(grants,e,!outgoing)
  links.push({name:dest.repo,branch:dest.branch,url:dest.url,repoId:dest.repoId,commit:dest.commit,path:dest.path,
    direction:outgoing?'outgoing':'incoming',resolved:true,line:e.endLine,endLine:e.targetLastLine,sourceLine:e.line})
 }
 return {links,partial}
}
function discover(edges,grants,pin,{path,line,limit=50,offset=0}){
 if(!positive(limit)||limit>100||line!=null&&!positive(line))fail('BAD_FRAME')
 const matches=edges.filter(e=>line==null||[true,false].some(side=>{
  const p=endpoint(grants,e,side)
  return p.repo===pin.repo&&p.path===path&&p.start<=line&&line<=p.end
 }))
 return {total:matches.length,pending:false,items:matches.slice(offset,offset+limit).map(e=>({
  from:endpoint(grants,e,true),to:endpoint(grants,e,false),kind:e.relation||e.kind,status:e.status,claim:e.resource}))}
}
export async function query({file,op,args:a,repositories,read,search,paths}){
 if(!a||!['usages','evidence','related'].includes(op))fail('BAD_FRAME')
 const data=await load(file)
 const atlas=op==='evidence'&&a.op==='atlas'
 const grants=scope(data,repositories,atlas?a.pins:undefined,paths)
 const {offset=0,path}=a
 if(!Number.isSafeInteger(offset)||offset<0)fail('BAD_FRAME')
 const pin=!atlas||path!=null?focus(grants,a):undefined
 if(op==='usages')return usages(data,pin,a,read,search)
 if(!atlas&&!path)fail('BAD_FRAME')
 const list=path!=null?indices.get(data).get(key(pin.repo,path))??[]:data.links
 const edges=path==null&&grants.size===data.repositories.length&&[...grants.values()].every(r=>!r.scoped)
  ?current.get(data):list.filter(e=>visible(grants,e))
 if(op==='related')return related(edges,grants,pin)
 if(a.op==='discover')return discover(edges,grants,pin,a)
 if(!atlas)fail('BAD_FRAME')
 const release=hash([data.release,path,pin?.repo,[...grants.values()].map(r=>[r.repo,r.commit,r.branch,r.scoped?r.files:null])])
 if((offset||a.release!=null)&&a.release!==release)fail('STALE')
 let layer
 if(a.architectureRepo!==undefined||a.architectureCommit!==undefined){
  if(path!=null)fail('BAD_FRAME')
  const active=focus(grants,{repo:a.architectureRepo,commit:a.architectureCommit})
  if(!offset)layer=project(data,active)
 }
 const links=edges.slice(offset,offset+4096)
 return {release,items:[],warnings:[],batches:[],pending:false,total:edges.length,
  repositories:offset?[]:[...grants.values()].map(({repo,commit,files,url,branch,web})=>({repo,commit,files:path!=null?undefined:files,
    includeDirs:path!=null?repositories.find(r=>r.name===repo).includeDirs??[]:undefined,url,branch,web})),
  links,next:offset+links.length<edges.length?offset+links.length:null,...layer}
}

// A search occurrence only locates a file. Roles come from the same syntax
// extractor as the viewer and remain navigational; no call edge is inferred.
async function usages(data,pin,{symbol,anchor,cursor},read,search){
 if(typeof symbol!=='string'||symbol.length>256||!/^[$_\p{ID_Start}][$\u200c\u200d\p{ID_Continue}]*$/u.test(symbol))fail('BAD_FRAME')
 const {repo,commit,paths}=pin
 const parser=syntax
 const prefix=repo+'/'+commit+'/'
 const get=async path=>{
  if(!paths.has(path))fail('FORBIDDEN')
  const text=data.texts[prefix+path]
  if(typeof text==='string')return text
  const file=await read({repo,commit,path})
  if(file?.commit!==commit||file.path!==path||typeof file.body!=='string')fail('STALE')
  return file.body
 }
 const extract=(path,body,status)=>parser.symbolOccurrences(path,body,status).filter(x=>x.name===symbol)
 if(anchor){
  const {line,column,path,kind}=anchor
  if(!positive(line)||!positive(column)||!['call','declaration'].includes(kind)||cursor!=null)fail('BAD_FRAME')
  const rows=extract(path,await get(path),{truncated:false})
  if(!rows.some(x=>x.line===line&&x.column===column&&(x.kind==='declaration'||kind==='declaration'&&x.kind==='call')))fail('STALE')
 }
 const candidates=new Set()
 let incomplete=false
 if(search&&symbol.length<=200){
  const result=await search({repo,query:symbol})
  incomplete=!!result.partial
  for(const item of result.items){
   if(item.repo!==repo||item.commit!==commit||!paths.has(item.path))continue
   if(parser.isSourcePath(item.path))candidates.add(item.path)
  }
 }
 for(const path of paths){
  if(!parser.isSourcePath(path))continue
  const text=data.texts[prefix+path]
  if(text?.includes(symbol))candidates.add(path)
  if((!search||symbol.length>200)&&text===undefined)incomplete=true
 }
 const ordered=[...candidates].sort()
 const batch=hash([data.release,repo,commit,symbol,ordered])
 let start=0,pos=0
 if(cursor!=null){
  if(typeof cursor!=='string'||!/^([a-f0-9]{64}):\d+:\d+$/.test(cursor)||cursor.length>96)fail('BAD_FRAME')
  const [tag,i,k]=cursor.split(':')
  start=Number(i);pos=Number(k)
  if(tag!==batch||start>=ordered.length||!Number.isSafeInteger(pos))fail('STALE')
 }
 const items=[],hints=[]
 let bytes=0
 for(let i=start;i<ordered.length;i++){
  const path=ordered[i]
  if(!anchor&&(i-start>=128||bytes>=16*1024*1024))return {items,next:batch+':'+i+':0',truncated:incomplete}
  if(anchor&&path===anchor.path)continue
  if(anchor&&(hints.length>=256||bytes>=32*1024*1024)){incomplete=true;break}
  const status={truncated:false}
  let body,hits
  try{
   body=await get(path)
   bytes+=Buffer.byteLength(body)
   hits=extract(path,body,status)
  }catch{incomplete=true;continue}
  incomplete||=status.truncated
  if(anchor){
   if(hits.some(x=>x.kind===anchor.kind))hints.push(path)
   continue
  }
  if(i===start&&pos>hits.length)fail('STALE')
  const lines=hits.length?body.split('\n'):[]
  for(let j=i===start?pos:0;j<hits.length;j++){
   if(items.length>=500)return {items,next:batch+':'+i+':'+j,truncated:incomplete}
   const {line,column,kind}=hits[j],raw=lines[line-1]
   if(!raw?.startsWith(symbol,column-1)){incomplete=true;continue}
   items.push({path,line,column,kind,text:raw.length>2048?symbol:raw.replace(/\r$/,''),indexed:false,provenance:'syntax'})
  }
 }
 return anchor?{paths:hints,partial:incomplete}:{items,truncated:incomplete}
}
