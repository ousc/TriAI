// Read-only public atlas. Cache the validated publication, never a visitor's
// grants, response or cursor. The host supplies the path and catalog.
import {createHash} from 'node:crypto'
import * as syntax from '../src/pages/documents/sourceTargets.ts'

const fail=code=>{throw Error(code)}
const hash=value=>createHash('sha256').update(JSON.stringify(value)).digest('hex')
const positive=n=>Number.isSafeInteger(n)&&n>0
function scope(index,repositories,pins){
 if(pins!=null&&!Array.isArray(pins))fail('BAD_FRAME')
 const grants=new Map()
 for(const row of repositories){
  const request=pins?.find(p=>p.name===row.name)
  if(pins&&!request)continue
  const repo=index.repositories.find(r=>r.repo===row.name)
  const branch=row.branches.find(b=>b.commit===repo?.commit&&(!request||b.name===request.branch&&b.commit===request.commit))
  if(!branch||!repo||request?.url!=null&&row.url!==request.url)continue
  const dirs=row.includeDirs??[]
  const paths={has:path=>!dirs.length||dirs.some(dir=>path.startsWith(dir+'/'))}
  grants.set(row.name,{...repo,url:row.url,repoId:row.repoId,branch:branch.name,dirs,paths})
 }
 if(!grants.size)fail('FORBIDDEN')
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
export async function query({index,op,args:a,repositories,read,search}){
 const atlas=op==='evidence'&&a.op==='atlas'
 const grants=scope(index,repositories,atlas?a.pins:undefined)
 const {offset=0,path}=a
 if(!Number.isSafeInteger(offset)||offset<0)fail('BAD_FRAME')
 const pin=!atlas||path!=null?focus(grants,a):undefined
 if(op==='usages'){
  const layer=await index.layer(pin.repo)
  pin.paths=new Set((await index.files(pin.repo)).filter(p=>pin.paths.has(p)))
  return usages({...layer,release:index.release},pin,a,read,search)
 }
 if(!atlas&&!path)fail('BAD_FRAME')
 const release=hash([index.release,a.mapFocus,path,pin?.repo,[...grants.values()].map(r=>[r.repo,r.commit,r.branch,r.dirs])])
 if(atlas&&(offset||a.release!=null)&&a.release!==release)fail('STALE')
 let layer,next=null,rows=[]
 if(path!=null)rows=await index.at(pin.repo,path)
 else if(a.architectureRepo!=null){
  const active=focus(grants,{repo:a.architectureRepo,commit:a.architectureCommit})
  layer=await index.layer(active.repo)
  if(active.dirs.length){
   const ok=path=>active.paths.has(path)
   layer.architecture=layer.architecture?.filter(f=>f.evidence.every(e=>ok(e.file.path))&&
    (!f.attrs.members||JSON.parse(f.attrs.members).every(ok)))
   delete layer.hierarchy
   const prefix=active.repo+'/'+active.commit+'/'
   for(const key of Object.keys(layer.texts))if(!ok(key.slice(prefix.length)))delete layer.texts[key]
  }
 }else if(a.mapFocus!==undefined){
  if(typeof a.mapFocus!=='string'||a.mapFocus&&!grants.has(a.mapFocus))fail('BAD_FRAME')
  rows=await index.map(Object.fromEntries([...grants].map(([k,p])=>[k,p.dirs])),a.mapFocus||null)
 }else{
  rows=await index.edges(offset,4096)
  if(offset+rows.length<index.count)next=offset+rows.length
 }
 const links=rows.filter(e=>visible(grants,e))
 if(op==='related')return related(links,grants,pin)
 if(a.op==='discover')return discover(links,grants,pin,a)
 if(!atlas)fail('BAD_FRAME')
 const result=[]
 if(!offset)for(const {repo,commit,url,branch,web,paths,dirs} of grants.values()){
  const compact=a.mapFocus!==undefined&&a.mapFocus!==repo
  const files=path!=null?undefined:compact?[...new Set(links.flatMap(e=>[...(e.source===repo?[e.from]:[]),...(e.target===repo?[e.to]:[])]))].sort():(await index.files(repo)).filter(p=>paths.has(p))
  const fileCount=dirs.length?await index.countFiles(repo,dirs):grants.get(repo).count
  result.push({repo,commit,url,branch,web,files,fileCount,includeDirs:dirs})
 }
 return {release,items:[],warnings:[],batches:[],pending:false,repositories:result,links,next,...layer}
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
