import {normalizeDirs} from './dev-scope.mjs'
// Explicit immutable file links and separately labelled static FFI/IPC candidates.
import {execFile} from 'node:child_process'
import {promisify} from 'node:util'
import {realpath} from 'node:fs/promises'
import {identity} from './dev-source.mjs'
import {safeOrigin} from './dev-origin.mjs'

const run=promisify(execFile)
const full=/^(?:[a-f0-9]{40}|[a-f0-9]{64})$/
const fail=code=>{throw Error(code)}
const env={PATH:'/usr/bin:/bin',GIT_ALLOW_PROTOCOL:'',GIT_CONFIG_GLOBAL:'/dev/null',GIT_CONFIG_NOSYSTEM:'1',GIT_NO_REPLACE_OBJECTS:'1',GIT_NO_LAZY_FETCH:'1',GIT_TERMINAL_PROMPT:'0'}
function repoKey(host,slug){
 return host.toLowerCase()+'/'+(host.toLowerCase()==='github.com'?slug.toLowerCase():slug)
}
function origin(entry){
 const url=safeOrigin(entry.item.url??entry.origin)
 const m=url?.match(/^(?:https:\/\/|ssh:\/\/(?:git@)?|git@)(github\.com|gitcode\.com)[/:]([\w.-]+\/[\w.-]+)$/i)
 return m&&repoKey(m[1],m[2].replace(/\.git$/,''))
}
function validPath(path){
 return typeof path==='string'&&path.length<=4096&&!/[\p{Cc}\\]/u.test(path)&&path.split('/').every(p=>p&&p!=='.'&&p!=='..')
}
function* references(text,path){
 const markdown=/\.(?:md|mdx|markdown|mdown)$/i.test(path)
 const hashComments=/\.(?:py|rb|sh|bash|toml|ya?ml|pl|r)$/i.test(path)
 let block='',lineNumber=0
 for(const rawLine of text.split('\n')){
  lineNumber++
  let line=rawLine
  if(!markdown){
   let quote='',start=0
   const parts=[]
   for(let i=0;i<line.length;i++){
    if(block){
     if(line.startsWith(block,i)){
      parts.push(line.slice(start,i))
      i+=block.length-1;block=''
     }
     continue
    }
    if(quote){if(line[i]==='\\')i++;else if(line[i]===quote)quote='';continue}
    if('"\x27\x60'.includes(line[i])){quote=line[i];continue}
    if(line.startsWith('/*',i)){block='*/';start=i+2;i++;continue}
    if(line.startsWith('<!--',i)){block='-->';start=i+4;i+=3;continue}
    if(line.startsWith('//',i)||hashComments&&line[i]==='#'){parts.push(line.slice(i));break}
   }
   if(block)parts.push(line.slice(start))
   if(!parts.length)continue
   line=parts.join(' ')
  }
  for(const m of line.matchAll(/https:\/\/(github\.com|gitcode\.com)\/([\w.-]+\/[\w.-]+)\/blob\/([^/\s]+)\/([^\s<>"'`\])?#]+)(?:#([^\s<>"'`\])]*))?/gi)){
   const [,host,slug,pin,raw,anchor]=m
   let file
   try{file=decodeURIComponent(raw)}catch{continue}
   if(!validPath(file))continue
   const range=anchor?.match(/^L([1-9]\d*)(?:-L?([1-9]\d*))?$/)
   const line=range?Number(range[1]):undefined,endLine=range?.[2]?Number(range[2]):undefined
   const invalid=anchor!==undefined&&(!range||!Number.isSafeInteger(line)||endLine!==undefined&&(!Number.isSafeInteger(endLine)||endLine<line))
   yield {key:repoKey(host,slug.replace(/\.git$/,'')),slug,commit:pin.toLowerCase(),path:file,line,endLine,sourceLine:lineNumber,invalid}
  }
 }
}

export async function related(session,args){
 const snapshot=session.local
 const active=snapshot.get(identity(args))
 const {path,branch,commit}=args
 if(!active||args.repoId!==undefined&&args.repoId!==active.hash||!validPath(path)||!full.test(commit)||!active.item.branches.some(b=>b.name===branch&&b.commit===commit))fail('FORBIDDEN')
 const end=Date.now()+8000
 let remaining=24*1024*1024,files=80,partial=false
 const links=[],cache=new Map()
 async function git(entry,...argv){
  if(snapshot!==session.local)fail('STALE')
  if(Date.now()>=end)fail('LIMIT')
  if(await realpath(entry.repo)!==entry.repo)fail('FORBIDDEN')
  return (await run('/usr/bin/git',['--literal-pathspecs','-c','core.hooksPath=/dev/null',...argv],
   {cwd:entry.repo,env,encoding:'buffer',timeout:Math.max(1,Math.min(2500,end-Date.now())),maxBuffer:8*1024*1024})).stdout
 }
 async function read(entry,rev,file){
  const dirs=normalizeDirs(entry.item.includeDirs)
  if(dirs.length&&!dirs.some(dir=>file.startsWith(dir+"/")))return null
  const key=JSON.stringify([entry.hash,rev,file])
  if(cache.has(key))return cache.get(key)
  if(--files<0||remaining<=0)fail('LIMIT')
  const tree=await git(entry,'ls-tree','-lz',rev,'--',file)
  const match=/^100(?:644|755) blob [\da-f]+ +([0-9]+)\t([^\0]+)\0$/.exec(tree.toString())
  if(!match||match[2]!==file)return null
  const size=Number(match[1])
  if(size>8*1024*1024||size>remaining)fail('LIMIT')
  remaining-=size
  const bytes=await git(entry,'cat-file','blob',rev+':'+file)
  if(bytes.includes(0))return null
  const text=new TextDecoder('utf8',{fatal:true}).decode(bytes)
  cache.set(key,text)
  return text
 }
 const entries=[...snapshot.values()]
 const here=origin(active)
 const text=await read(active,commit,path)
 if(text===null)fail('BAD_FRAME')
 const counts=new Map()
 function inRange(ref,body){
  if(ref.invalid||!ref.line)return !ref.invalid
  if(!counts.has(body)){
   let count=Number(!body.endsWith('\n'))
   for(let i=0;i<body.length;i++)if(body[i]==='\n')count++
   counts.set(body,count)
  }
  return (ref.endLine??ref.line)<=counts.get(body)
 }
 const descriptor=(e,b)=>({name:e.item.name,url:e.item.url,branch:b.name,commit:b.commit,repoId:e.hash})
 const navigation=import('./dev-cross-navigation.mjs')
  .then(({crossNavigation})=>crossNavigation(session,active,args,entries,{descriptor,validPath,end,limit:100}))
  .catch(()=>({links:[],partial:true}))
 for(const ref of references(text,path)){
  if(links.length>=100||Date.now()>=end){partial=true;break}
  if(here===ref.key)continue
  const {key,slug,invalid,...file}=ref
  const row={direction:'outgoing',resolved:false,name:slug,...file}
  const candidates=entries.filter(e=>origin(e)===key)
  const matched=candidates.filter(e=>e.item.branches.some(b=>b.commit===ref.commit))
  if(!full.test(ref.commit))row.reason='NO_PIN'
  else if(!candidates.length)row.reason='NO_REPOSITORY'
  else if(!matched.length)row.reason='NO_COMMIT'
  else if(matched.length>1)row.reason='AMBIGUOUS'
  else{
   const e=matched[0],b=e.item.branches.find(b=>b.commit===ref.commit)
   try{
    const target=await read(e,b.commit,ref.path)
    if(target===null)row.reason='NO_FILE'
    else if(!inRange(ref,target))row.reason='NO_LINE'
    else Object.assign(row,descriptor(e,b),{resolved:true})
   }catch{partial=true;continue}
  }
  links.push(row)
 }
 let searches=20
 if(!here||entries.some(e=>e!==active&&origin(e)===here&&e.item.branches.some(b=>b.commit===commit)))partial=true
 else outer:for(const e of entries){
  if(e===active||origin(e)===here)continue
  const seen=new Set()
  for(const b of e.item.branches){
   if(!full.test(b.commit)||seen.has(b.commit))continue
   seen.add(b.commit)
   if(--searches<0||Date.now()>=end||links.length>=100){partial=true;break outer}
   let names
   try{
    names=await git(e,'grep','--no-textconv','--threads=1','-IlziF','-e','/blob/'+commit+'/',b.commit,'--')
   }catch(error){if(error.code!==1)partial=true;continue}
   for(const name of names.toString().split('\0')){
    if(!name.startsWith(b.commit+':'))continue
    const file=name.slice(b.commit.length+1)
    if(!validPath(file))continue
    if(files<=0||Date.now()>=end||links.length>=100){partial=true;break outer}
    try{
     const content=await read(e,b.commit,file)
     if(!content)continue
     for(const ref of references(content,file)){
      if(ref.key!==here||ref.commit!==commit||ref.path!==path||!inRange(ref,text))continue
      links.push({direction:'incoming',resolved:true,...descriptor(e,b),path:file,line:ref.line,endLine:ref.endLine,sourceLine:ref.sourceLine})
      if(links.length>=100){partial=true;break outer}
     }
    }catch{partial=true}
   }
  }
 }
 const candidates=await navigation
 if(session.local!==snapshot)fail('STALE')
 return {links:[...links,...candidates.links],partial:partial||candidates.partial}
}
