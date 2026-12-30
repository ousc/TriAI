import {normalizeDirs} from './dev-scope.mjs'
// Cross-repository retrieval produces locations, never resolved semantic edges.
// A caller can only read the exact commit of an active, unambiguous grant.
import {createHash} from 'node:crypto'
import {execFile} from 'node:child_process'
import {realpath} from 'node:fs/promises'
import {promisify} from 'node:util'

const exec=promisify(execFile)
const env={PATH:'/usr/bin:/bin',GIT_CONFIG_GLOBAL:'/dev/null',GIT_CONFIG_NOSYSTEM:'1',
 GIT_ALLOW_PROTOCOL:'',GIT_NO_LAZY_FETCH:'1',GIT_NO_REPLACE_OBJECTS:'1',GIT_TERMINAL_PROMPT:'0'}
const oid=/^(?:[0-9a-f]{40}|[0-9a-f]{64})$/
const fail=code=>{throw Error(code)}
const validPath=p=>typeof p==='string'&&p.length<=4096&&!/[\\\p{Cc}]/u.test(p)&&p.split('/').every(s=>s&&s!=='.'&&s!=='..')
const decode=b=>new TextDecoder('utf-8',{fatal:true,ignoreBOM:true}).decode(b)
const limit=8*1024*1024
const responseLimit=7900
const size=x=>JSON.stringify(x).length
const flags=['--literal-pathspecs','-c','core.hooksPath=/dev/null','-c','protocol.allow=never']

async function git(pin,args,maxBuffer=limit){
 pin.check()
 try{
  const {stdout}=await exec('/usr/bin/git',[...flags,...args],
    {cwd:pin.cwd,env,encoding:'buffer',timeout:15000,maxBuffer})
  pin.check()
  return stdout
 }catch(e){
  pin.check()
  if(args[0]==='grep'){
   if(e.code===1&&!e.stderr?.length)return Buffer.alloc(0)
   // Only use complete lines from an interrupted scan; never claim completeness.
   if((e.killed||e.code==='ERR_CHILD_PROCESS_STDIO_MAXBUFFER')&&Buffer.isBuffer(e.stdout)){
    pin.partial=true
    return e.stdout
   }
  }
  fail('UNAVAILABLE')
 }
}

async function files(pin,paths){
 const out=await git(pin,['ls-tree','-zl',pin.commit,'--',...paths])
 const rows=new Map()
 for(const raw of decode(out).split('\0')){
  const m=/^100(?:644|755) blob ([0-9a-f]+) +(\d+)\t(.+)$/u.exec(raw)
  if(m&&oid.test(m[1])&&validPath(m[3]))rows.set(m[3],{hash:m[1],bytes:Number(m[2])})
 }
 return rows
}

async function read(pin,args){
 const {repo,commit,path}=args
 if(!validPath(path))fail('BAD_FRAME')
 if(pin.dirs.length&&!pin.dirs.some(dir=>path.startsWith(dir+"/")))fail("FORBIDDEN")
 const blob=(await files(pin,[path])).get(path)
 if(!blob)fail('STALE')
 if(blob.bytes>limit)fail('LIMIT')
 const bytes=await git(pin,['cat-file','blob',blob.hash])
 if(bytes.length!==blob.bytes)fail('STALE')
 if(bytes.includes(0))fail('BINARY')
 return excerpt(args,bytes)
}
export function excerpt(args,bytes){
 const {repo,commit,path}=args
 let body
 try{body=decode(bytes).replaceAll('\r\n','\n')}catch{fail('BINARY')}
 let {start,end}=args
 if(args.op==='locate'){
  if(typeof args.text!=='string'||args.text.length>8000||!args.text.trim())fail('BAD_FRAME')
  const text=args.text.replaceAll('\r\n','\n')
  const padded='\n'+body+'\n',needle='\n'+text+'\n'
  const at=padded.indexOf(needle)
  if(at<0)fail('STALE')
  if(padded.indexOf(needle,at+1)>=0)fail('AMBIGUOUS')
  start=1
  for(let i=0;i<at;i++)if(body[i]==='\n')start++
  end=start+text.split('\n').length-1
 }
 if(!Number.isSafeInteger(start)||!Number.isSafeInteger(end)||start<1||end<start||end-start>=200)fail('BAD_FRAME')
 let first=0
 for(let line=1;line<start;line++){
  first=body.indexOf('\n',first)+1
  if(!first)fail('STALE')
 }
 let last=first
 for(let line=start;line<=end;line++){
  last=body.indexOf('\n',last)
  if(last<0){if(line<end)fail('STALE');last=body.length}
  if(line<end)last++
 }
 const text=body.slice(first,last)
 if(!text.trim())fail('STALE')
 const row={repo,commit,path,start,end,text,digest:createHash('sha256').update(bytes).digest('hex')}
 if(size(row)>responseLimit)fail('LIMIT')
 return row
}

async function search(pin,query){
 const {repo,commit}=pin
 const data=await git(pin,['grep','--no-textconv','--no-color','--threads=2','-InzF','-e',query,commit,'--',...pin.dirs.map(d=>d+'/')],2*1024*1024)
 const rows=[]
 // git grep -n -z returns revision:path NUL line NUL text LF.
 for(let i=0;i<data.length;){
  const a=data.indexOf(0,i),b=data.indexOf(0,a+1),c=data.indexOf(10,b+1)
  if(a<0||b<0||c<0){pin.partial=true;break}
  const begin=i
  i=c+1
  let name,text
  try{
   name=decode(data.subarray(begin,a))
   text=decode(data.subarray(b+1,c)).replace(/\r$/,'')
  }catch{pin.partial=true;continue}
  const path=name.slice(commit.length+1)
  const line=Number(data.subarray(a+1,b).toString())
  const at=text.indexOf(query)
  if(!name.startsWith(commit+':')||!validPath(path)||!Number.isSafeInteger(line)||line<1||at===-1){pin.partial=true;continue}
  const left=Math.max(0,at-80)
  const snippet=text.length<=360?text:text.slice(left,left+360)
  // Rank plausible declarations and headings for inspection, not for publication.
  const rank=(/^\s*#{1,6}\s|\b(?:class|struct|interface|func|function|enum|trait|fn|def|type)\s/.test(text)?4:0)
   +(/\.(?:cj|ets|cpp|cc|c|h|hpp|rs|ts|js|py|java|md)$/i.test(path)?2:0)
   -(/(^|\/)(?:tests?|fixtures?|examples?)\//i.test(path)?3:0)
  rows.push({rank,row:{repo,commit,path,start:line,end:line,text:snippet}})
 }
 rows.sort((a,b)=>b.rank-a.rank)
 if(rows.length>100)pin.partial=true
 const best=rows.slice(0,100).map(x=>x.row)
 const paths=[...new Set(best.map(r=>r.path))]
 const regular=new Map()
 for(let i=0;i<paths.length;i+=20)for(const [path,meta] of await files(pin,paths.slice(i,i+20)))regular.set(path,meta)
 return best.filter(r=>{
  const usable=regular.has(r.path)&&regular.get(r.path).bytes<=limit
  if(!usable)pin.partial=true
  return usable
 })
}

export async function evidence(session,args){
 const local=session.local
 if(args?.op==='atlas'){
  const {atlas}=await import('./dev-atlas.mjs')
  if(local!==session.local)fail('STALE')
  return atlas(session,args)
 }
 if(local&&args?.op==='discover'){
  if(!validPath(args.path)||typeof args.repo!=='string'||!oid.test(args.commit))fail('BAD_FRAME')
  const {discoverQuery}=await import('./dev-discover-query.mjs')
  if(local!==session.local)fail('STALE')
  return discoverQuery(session,args)
 }
 if(!local||!args||!['read','locate','search'].includes(args.op))fail('BAD_FRAME')
 const searching=args.op==='search'
 if((!searching||args.repo!==undefined)&&(typeof args.repo!=='string'||!args.repo.trim()))fail('BAD_FRAME')
 if(!searching&&(typeof args.commit!=='string'||!oid.test(args.commit)))fail('BAD_FRAME')
 if(searching&&(typeof args.query!=='string'||!args.query.trim()||args.query.length>200||/\p{Cc}/u.test(args.query)))fail('BAD_FRAME')
 const seen=new Set(),pins=[]
 for(const [key,entry] of local){
  const repo=entry.item.name
  if(args.repo!==undefined&&args.repo!==repo)continue
  if(seen.has(repo))fail('AMBIGUOUS')
  seen.add(repo)
  for(const commit of new Set(entry.item.branches.map(ref=>ref.commit))){
   if(!oid.test(commit)||(!searching&&commit!==args.commit))continue
   const cwd=entry.offline??entry.repo
   function check(){
    if(session.local!==local||local.get(key)!==entry||entry.item.name!==repo||
       (entry.offline??entry.repo)!==cwd||!entry.item.branches.some(ref=>ref.commit===commit))fail('STALE')
   }
   pins.push({repo,commit,cwd,check,dirs:normalizeDirs(entry.item.includeDirs),partial:false})
  }
 }
 if(!seen.size)fail('FORBIDDEN')
 if(!pins.length)fail('STALE')
 async function prepare(pin){
  if(!pin.cwd||await realpath(pin.cwd).catch(()=>null)!==pin.cwd)fail('FORBIDDEN')
  const type=await git(pin,['cat-file','-t',pin.commit])
  if(type.toString().trim()!=='commit')fail('STALE')
 }
 if(!searching){
  await prepare(pins[0])
  const result=await read(pins[0],args)
  pins[0].check()
  return result
 }
 const results=[],todo=pins.entries(),deadline=Date.now()+20000
 let partial=false
 async function worker(){
  for(const [i,pin] of todo){
   if(Date.now()>=deadline){partial=true;break}
   try{
    await prepare(pin)
    results[i]=await search(pin,args.query)
    if(pin.partial)partial=true
   }catch(e){
    if(e.message==='STALE'||args.repo!==undefined)throw e
    partial=true
   }
  }
 }
 await Promise.all(Array.from({length:Math.min(4,pins.length)},worker))
 for(const pin of pins)pin.check()
 // Interleave repositories so a common spelling in one cannot crowd out the others.
 const items=[]
 for(let i=0;i<100;i++){
  let any=false
  for(const group of results){
   if(!group?.[i])continue
   any=true
   if(size({items:[...items,group[i]],partial:false})>responseLimit){partial=true;continue}
   items.push(group[i])
  }
  if(!any)break
 }
 return {items,partial}
}
