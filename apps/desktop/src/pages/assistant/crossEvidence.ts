import {workspaceBrowser} from "@/api/workspaceBrowser"
import type {ManagedRepository} from '../../browser-dev/local'

async function localRepositories():Promise<ManagedRepository[]>{
  if(!workspaceBrowser)throw Error('UNAVAILABLE')
  const bridge=await import('../../browser-dev/local')
  return bridge.localRepositories()
}

type Site={repo:string;commit:string;path:string;start:number;end:number}
type Pin=Pick<Site,'repo'|'commit'>
type Span=Site&{text:string;digest:string;excerptDigest:string;repoId:string;branches:string[]}
type Row={
  id:string;keys:string[];provider:string;created:number;status:'candidate';origin:'agent'
  kind:'关联'|'引用';claim:string;from:Span;to:Span
}
type Input=Record<string,unknown>
const only=(input:Input,allowed:string[])=>Object.keys(input).every(k=>allowed.includes(k))
const line=(x:unknown):x is number=>Number.isSafeInteger(x)&&Number(x)>0
const valid=(s:Input):s is Site=>typeof s.repo==='string'&&!!s.repo&&typeof s.commit==='string'&&
  /^(?:[a-f0-9]{40}|[a-f0-9]{64})$/.test(s.commit)&&typeof s.path==='string'&&s.path.length<=4096&&
  !/[\\\p{Cc}]/u.test(s.path)&&s.path.split('/').every(k=>k&&k!=='.'&&k!=='..')&&
  line(s.start)&&line(s.end)&&s.end>=s.start
const where=({repo,commit,path,start,end}:Site)=>({repo,commit,path,start,end})
const describe=(s:Span)=>({...where(s),digest:s.digest,excerptDigest:s.excerptDigest})
const key=(repoId:string,path:string)=>JSON.stringify([repoId,path])
const sha=async(text:string)=>Array.from(new Uint8Array(await crypto.subtle.digest('SHA-256',new TextEncoder().encode(text))),
  b=>b.toString(16).padStart(2,'0')).join('')
function unique(repos:ManagedRepository[],name:string){
  const hits=repos.filter(r=>r.name===name)
  const repo=hits[0]
  if(hits.length!==1||!repo.repoId)throw Error('AMBIGUOUS')
  return {...repo,repoId:repo.repoId}
}
function granted(repos:ManagedRepository[],pin:Pin){
  const repo=unique(repos,pin.repo)
  const branches=repo.branches.filter(b=>b.commit===pin.commit).map(b=>b.name).sort()
  if(!branches.length)throw Error('STALE')
  return {repoId:repo.repoId,branches}
}

// The server reads only regular files at a granted commit. A move must match
// one complete, unique excerpt. Reusing a line number is never sufficient.
async function read(repos:ManagedRepository[],site:Site,signal:AbortSignal,prior?:Span):Promise<Span>{
  const binding=granted(repos,site)
  if(prior&&binding.repoId!==prior.repoId)throw Error('STALE')
  const {repo,commit,path}=site
  const body=prior?{op:'locate',repo,commit,path,text:prior.text}:{op:'read',...where(site)}
  const res=await fetch('/__triai/evidence',{method:'POST',headers:{'Content-Type':'application/json','x-triai-dev':'1'},
    credentials:'same-origin',redirect:'error',cache:'no-store',signal,body:JSON.stringify(body)})
  const {result:s,error}=await res.json()
  if(!res.ok||error||!s||!valid({...s})||s.repo!==repo||s.path!==path||s.commit!==commit||
    typeof s.text!=='string'||!s.text.trim()||!(/^[0-9a-f]{64}$/.test(s.digest))||
    (prior?s.text!==prior.text:s.start!==site.start||s.end!==site.end))throw Error('STALE')
  return {...where(s),...binding,text:s.text,digest:s.digest,excerptDigest:await sha(s.text)}
}

// This store contains unreviewed proposals, never published facts. Index both
// endpoints so reads can revalidate just the affected file and its neighbours.
function storage(signal:AbortSignal,file?:string,row?:Row):Promise<Row[]>{
  signal.throwIfAborted()
  return new Promise((resolve,reject)=>{
    const request=indexedDB.open('triai-agent-evidence/1'+(document.documentElement.dataset.account??''),1)
    request.onupgradeneeded=()=>request.result.createObjectStore('proposals',{keyPath:'id'})
      .createIndex('files','keys',{multiEntry:true})
    request.onerror=()=>reject(request.error)
    request.onsuccess=()=>{
      const db=request.result
      if(signal.aborted){db.close();reject(signal.reason);return}
      const tx=db.transaction('proposals',row?'readwrite':'readonly')
      const abort=()=>{try{tx.abort()}catch{/* already settled */}}
      signal.addEventListener('abort',abort,{once:true})
      const close=()=>{signal.removeEventListener('abort',abort);db.close()}
      tx.onabort=()=>{close();reject(tx.error??signal.reason)}
      const store=tx.objectStore('proposals')
      if(row)store.put(row)
      const query=row?store.get(row.id):file?store.index('files').getAll(file):store.getAll()
      tx.oncomplete=()=>{close();resolve(row?[query.result]:query.result)}
    }
  })
}
function nextPin(repos:ManagedRepository[],old:Span,focus?:Pin){
  const repo=unique(repos,old.repo)
  if(repo.repoId!==old.repoId)throw Error('STALE')
  const commits=new Set(repo.branches.filter(b=>old.branches.includes(b.name)).map(b=>b.commit))
  const commit=focus?.repo===old.repo?focus.commit:commits.size===1?[...commits][0]:undefined
  if(!commit||!commits.has(commit))throw Error('STALE')
  return {...where(old),commit}
}
async function refresh(row:Row,repos:ManagedRepository[],signal:AbortSignal,focus?:Pin){
  const current=async(old:Span)=>{
    const next=nextPin(repos,old,focus)
    const moved=old.commit!==next.commit
    const span=await read(repos,next,signal,moved?old:undefined)
    if(span.excerptDigest!==old.excerptDigest||(!moved&&span.digest!==old.digest))throw Error('STALE')
    return span
  }
  const [from,to]=await Promise.all([current(row.from),current(row.to)])
  // A changed file can change the meaning of identical words. Expose the
  // relocated witness only for review, without promoting the old claim.
  const changed=from.digest!==row.from.digest||to.digest!==row.to.digest
  return {id:row.id,kind:row.kind,origin:row.origin,claim:row.claim,provider:row.provider,created:row.created,
    status:changed?'review':row.status,from:describe(from),to:describe(to)}
}

export function crossEvidence(scope:string,source:Site,provider:string){
  const issued=new Map<string,{from:Span;to:Span}>()
  const invalid={error:'请检查仓库、提交和行号'}
  return async(action:string,args:Input,signal:AbortSignal)=>{
    signal.throwIfAborted()
    try{
      const repos=await localRepositories()
      signal.throwIfAborted()
      const origin=granted(repos,source)
      const ids=JSON.parse(scope)
      if(!Array.isArray(ids)||ids.at(-1)!==source.commit||!valid(source))return invalid
      if(ids.length===2&&ids[0]!==source.repo)return invalid
      if(ids[0]==='url'&&ids[1]!==unique(repos,source.repo).url)return invalid
      if(action==='source.discover'){
        const offset=args.offset??0
        if(!only(args,['offset','file'])||(offset!==0&&!line(offset))||
          (args.file!==undefined&&typeof args.file!=='boolean'))return invalid
        const {repo,commit,path,start}=source
        const res=await fetch('/__triai/evidence',{method:'POST',signal,credentials:'same-origin',
          redirect:'error',cache:'no-store',headers:{'Content-Type':'application/json','x-triai-dev':'1'},
          body:JSON.stringify({op:'discover',repo,commit,path,line:args.file?undefined:start,limit:4,offset})})
        const {result}=await res.json()
        if(!res.ok||!Array.isArray(result?.items))return {error:'关联索引暂不可用'}
        const strip=(s:Site & {excerpt:string})=>({...where(s),excerpt:s.excerpt.slice(0,300)})
        return {...result,items:result.items.map((row:{from:Parameters<typeof strip>[0],to:Parameters<typeof strip>[0],kind:string,status:string,claim:string})=>
          ({from:strip(row.from),to:strip(row.to),kind:row.kind,status:row.status,claim:row.claim}))}
      }
      if(action==='source.targets'){
        if(!only(args,['offset']))return invalid
        const offset=args.offset??0
        if(offset!==0&&!line(offset))return invalid
        const counts=new Map<string,number>()
        for(const repo of repos)counts.set(repo.name,(counts.get(repo.name)??0)+1)
        const pins=repos.flatMap(r=>counts.get(r.name)===1?
          r.branches.map(b=>({repo:r.name,branch:b.name,commit:b.commit})):[])
        return {items:pins.slice(offset,offset+25),next_offset:pins.length>offset+25?offset+25:null}
      }
      if(action==='source.inspect'){
        if(!only(args,['repo','commit','path','start','end'])||!valid(args))return invalid
        const [from,to]=await Promise.all([read(repos,source,signal),read(repos,args,signal)])
        const handle='cross-'+crypto.randomUUID()
        issued.set(handle,{from,to})
        return {...describe(to),text:to.text,handle}
      }
      if(action==='source.relate'){
        const {kind,claim,handle}=args
        if(!only(args,['kind','claim','handle'])||(kind!=='引用'&&kind!=='关联')||
          typeof claim!=='string'||!claim.trim()||claim.length>1200||typeof handle!=='string')return invalid
        const pair=issued.get(handle)
        if(!pair)return invalid
        issued.delete(handle)
        const [from,to]=await Promise.all([read(repos,source,signal),read(repos,pair.to,signal)])
        if([from,to].some((span,i)=>{
          const previous=i?pair.to:pair.from
          return previous.repoId!==span.repoId||previous.digest!==span.digest||previous.excerptDigest!==span.excerptDigest
        })||JSON.stringify(describe(from))===JSON.stringify(describe(to)))return invalid
        const id=await sha(JSON.stringify([provider,kind,claim,from.repoId,describe(from),to.repoId,describe(to)]))
        const keys=[...new Set([from,to].map(s=>key(s.repoId,s.path)))]
        const row:Row={id,keys,from,to,kind,claim,origin:'agent',provider,created:Date.now(),status:'candidate'}
        if((await storage(signal,undefined,row))[0]?.id!==id)throw Error('STALE')
        window.dispatchEvent(new CustomEvent('triai:source-links',{detail:scope}))
        return {saved:true,id,kind,claim,status:row.status,from:describe(from),to:describe(to)}
      }
      if(action==='source.relations'){
        const offset=args.offset??0
        if(!only(args,['history','offset'])||(offset!==0&&!line(offset))||
          (args.history!==undefined&&typeof args.history!=='boolean'))return invalid
        const rows=(await storage(signal,key(origin.repoId,source.path))).filter(row=>{
          try{return [row.from,row.to].every(s=>unique(repos,s.repo).repoId===s.repoId)}
          catch{return false}
        }).sort((a,b)=>b.created-a.created||a.id.localeCompare(b.id))
        const items=[]
        let stale=0
        for(const row of rows.slice(offset,offset+4)){
          if(args.history){
            items.push({id:row.id,kind:row.kind,claim:row.claim,provider:row.provider,status:'historical',
              from:describe(row.from),to:describe(row.to)})
            continue
          }
          try{items.push(await refresh(row,repos,signal,source))}
          catch{signal.throwIfAborted();stale++}
        }
        return {items,stale,next_offset:rows.length>offset+4?offset+4:null}
      }
      return invalid
    }catch{
      signal.throwIfAborted()
      return {error:'未能核对引用，请重新读取原文'}
    }
  }
}

export async function exportCrossLinks(pins:Pin[]):Promise<unknown[]>{
  const repos=await localRepositories()
  const signal=new AbortController().signal
  const items=[]
  for(const row of await storage(signal)){
    if(![row.from,row.to].every(s=>pins.some(p=>p.repo===s.repo&&p.commit===s.commit)))continue
    const item=await refresh(row,repos,signal)
    if(item.status==='candidate'&&[item.from,item.to].every(s=>pins.some(p=>p.repo===s.repo&&p.commit===s.commit)))items.push(item)
  }
  return items
}

export async function restoreCross(value:{from:Site;to:Site;kind:Row['kind'];provider?:string;claim?:string;created:number},repos:ManagedRepository[]){
 const signal=new AbortController().signal
 const {claim,kind,provider='builtin',created}=value
 if(!claim||!valid({...value.from})||!valid({...value.to}))throw Error('BAD_FRAME')
 const [from,to]=await Promise.all([read(repos,value.from,signal),read(repos,value.to,signal)])
 const id=await sha(JSON.stringify([provider,kind,claim,from.repoId,describe(from),to.repoId,describe(to)]))
 const keys=[...new Set([from,to].map(s=>key(s.repoId,s.path)))]
 await storage(signal,undefined,{id,keys,from,to,kind,claim,origin:'agent',provider,created,status:'candidate'})
 window.dispatchEvent(new Event('triai:source-links'))
}
