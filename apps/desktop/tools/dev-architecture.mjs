// The Rust producer has no ambient repository access. It requests paths
// only from the authorized manifest. Git receives immutable object IDs.
import {spawn} from 'node:child_process'
import {createInterface} from 'node:readline'
import {access,constants,stat} from 'node:fs/promises'
import {isAbsolute,join,resolve} from 'node:path'
import {homedir} from 'node:os'
import {fileURLToPath} from 'node:url'
import {once} from 'node:events'

const env={PATH:'/usr/bin:/bin',GIT_CONFIG_GLOBAL:'/dev/null',GIT_CONFIG_NOSYSTEM:'1',
 GIT_ALLOW_PROTOCOL:'',GIT_NO_LAZY_FETCH:'1',GIT_NO_REPLACE_OBJECTS:'1',GIT_TERMINAL_PROMPT:'0'}
const mb=1024*1024
const decoder=new TextDecoder('utf-8',{fatal:true,ignoreBOM:true})
const fail=()=>{throw Error('BAD_FRAME')}
// Check fixed application installation and Cargo output locations, never the
// inspected repository, request data or a visitor-specified executable.
export async function architectureExecutable(){
 const base=fileURLToPath(new URL('../../../target/',import.meta.url))
 const bin='triai-architecture'
 const home=homedir()
 const targets=[...new Set([process.env.CARGO_TARGET_DIR,base].filter(Boolean).map(p=>resolve(p)))]
 const paths=process.env.TRIAI_ARCHITECTURE_BIN?[process.env.TRIAI_ARCHITECTURE_BIN]:[
  ...targets.flatMap(root=>[join(root,'release',bin),join(root,'debug',bin)]),
  join(home,'.local/share/triai-mac-dev/bin',bin),join(home,'.local/bin',bin),
  join(process.env.CARGO_HOME||join(home,'.cargo'),'bin',bin)]
 for(const path of paths){
  if(!isAbsolute(path))continue
  try{
   await access(path,constants.X_OK)
   const st=await stat(path,{bigint:true})
   if(st.isFile())return {path,revision:[path,st.dev,st.ino,st.size,st.ctimeNs].join(':')}
  }catch{ /* Keep directory browsing available without a Rust installation. */ }
 }
}
function child(command,args,cwd){
 const p=spawn(command,args,{env,cwd,timeout:60000,stdio:['pipe','pipe','ignore']})
 p.stdin.on('error',()=>p.kill())
 p.on('error',()=>p.stdout.destroy())
 return p
}
async function git(cwd,args,input,limit){
 const p=child('/usr/bin/git',['-c','core.hooksPath=/dev/null','cat-file',...args],cwd)
 const exit=once(p,'close').then(([code])=>code===0,()=>false)
 p.stdin.end(input)
 const chunks=[]
 try{
  for await(const buf of p.stdout){
   if((limit-=buf.length)<0)fail()
   chunks.push(buf)
  }
  if(!await exit)fail()
  return Buffer.concat(chunks)
 }finally{if(p.exitCode===null)p.kill()}
}
async function* blobs(cwd,tree,paths,check){
 const ids=paths.map(path=>{
   const oid=tree.get(path)
   if(!/^(?:[a-f0-9]{40}|[a-f0-9]{64})$/.test(oid))fail()
   return oid
 })
 if(!ids.length)return
 const sizes=(await git(cwd,['--batch-check'],ids.join('\n')+'\n',128*ids.length)).toString().trimEnd().split('\n')
 for(let i=0;i<paths.length;){
  check()
  const batch=[],wanted=[]
  let size=0
  for(;i<paths.length&&batch.length<512&&size<2*mb;i++){
   const [oid,type,raw]=sizes[i].split(' '),n=Number(raw)
   if(oid!==ids[i]||type!=='blob'||!Number.isSafeInteger(n)||n<0)fail()
   batch.push([paths[i],oid,n,raw])
   if(n>8*mb)continue
   wanted.push(oid)
   size+=n
  }
  const bytes=wanted.length?await git(cwd,['--batch'],wanted.join('\n')+'\n',size+128*wanted.length):null
  let at=0,j=0
  for(const [path,id,n,raw] of batch){
   let body=null
   if(wanted[j]===id){
    const end=bytes.indexOf(10,at)
    if(end<0||bytes.toString('ascii',at,end)!==id+' blob '+raw||bytes[end+1+n]!==10)fail()
    const b=bytes.subarray(end+1,end+1+n)
    if(!b.includes(0))try{body=decoder.decode(b)}catch{}
    j++;at=end+n+2
   }
   yield {path,body}
  }
 }
}
async function analyze(bin,manifest,tree,cwd,check){
 const proc=child(bin,['--live'])
 const exit=once(proc,'close').then(([code])=>code===0,()=>false)
 const lines=createInterface({input:proc.stdout,crlfDelay:Infinity})[Symbol.asyncIterator]()
 async function write(value){
  if(proc.stdin.destroyed)fail()
  if(!proc.stdin.write(JSON.stringify(value)+'\n')){
   await Promise.race([once(proc.stdin,'drain'),exit.then(fail)])
  }
 }
 try{
  await write(manifest)
  const paths=JSON.parse((await lines.next()).value)
  if(!Array.isArray(paths)||paths.length>tree.size||new Set(paths).size!==paths.length)fail()
  let incomplete=false
  for await(const {body} of blobs(cwd,tree,paths,check)){
   if(body===null)incomplete=true
   await write(body)
  }
  proc.stdin.end()
  const result=JSON.parse((await lines.next()).value)
  if(!await exit)fail()
  return {...result,incomplete}
 }finally{if(proc.exitCode===null)proc.kill()}
}
// One weak result per immutable tree. Rechecking the grant remains mandatory
// on hits, including callers joining an in-flight analysis.
const projections=new WeakMap()
export async function liveArchitecture(entry,{repo,commit,files},check){
 const cwd=entry.offline??entry.repo
 if(entry.tree?.commit!==commit)throw Error('STALE')
 const tree=entry.tree.blobs
 const bin=await architectureExecutable()
 check()
 if(bin){
  const key=JSON.stringify([repo,commit,bin.revision])
  let cached=projections.get(tree)
  if(cached?.key!==key)cached=undefined
  const prior=cached?.value?.deref()
  if(prior)return prior
  const task=cached?.task??analyze(bin.path,{repo,commit,files},tree,cwd,check)
  projections.set(tree,{key,task})
  try{
   const {architecture,hierarchy,texts,links,incomplete}=await task
   check()
   if(!Array.isArray(architecture)||!texts||!Array.isArray(hierarchy))fail()
   const layer={architecture,hierarchy,texts,links,incomplete}
   if(projections.get(tree)?.task===task)projections.set(tree,{key,value:new WeakRef(layer)})
   return layer
  }catch{
   if(projections.get(tree)?.task===task)projections.delete(tree)
   check()
  }
 }
 // An absent producer must not turn directory names into component facts.
 const paths=files.filter(p=>/(?:^|\/)(?:readme(?:[._-].*)?|CMakeLists\.txt|BUILD\.gn|Cargo\.toml|package\.json|go\.mod|cjpm\.toml)$/i.test(p))
   .sort((a,b)=>a.length-b.length||(a<b?-1:1)).slice(0,96)
 const texts=Object.create(null)
 for await(const {path,body} of blobs(cwd,tree,paths,check)){
  if(body!==null)texts[[repo,commit,path].join('/')]=body
 }
 return {texts,incomplete:true}
}
