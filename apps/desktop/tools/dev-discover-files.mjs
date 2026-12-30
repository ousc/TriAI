import {normalizeDirs} from './dev-scope.mjs'
// Git-only input for discovery. Never resolve a revision through a working tree.
import {spawn} from 'node:child_process'
import {createHash} from 'node:crypto'
import {isAbsolute} from 'node:path'

const oid=/^(?:[a-f0-9]{40}|[a-f0-9]{64})$/
const env={PATH:'/usr/bin:/bin',GIT_CONFIG_GLOBAL:'/dev/null',GIT_CONFIG_NOSYSTEM:'1',
  GIT_NO_REPLACE_OBJECTS:'1',GIT_NO_LAZY_FETCH:'1',GIT_ALLOW_PROTOCOL:'',GIT_TERMINAL_PROMPT:'0',
  GIT_OPTIONAL_LOCKS:'0',LC_ALL:'C'}
const flags=['--literal-pathspecs','-c','core.hooksPath=/dev/null','-c','protocol.allow=never','-c','gc.auto=0']
const utf8=new TextDecoder('utf-8',{fatal:true,ignoreBOM:true})
const MAX_FILE=8*1024*1024, MAX_CACHE=64*1024*1024
const fail=message=>{throw Error(message)}

export function createReader(pins){
  const readers=new Map(),stats=Object.create(null),children=new Set(),cache=new Map()
  let closed=false,total=0
  for(const {repo,commit,cwd,includeDirs} of pins){
    if(typeof repo!=='string'||!repo||!isAbsolute(cwd)||typeof commit!=='string'||!oid.test(commit))fail('BAD_FRAME')
    if(readers.has(repo))fail('AMBIGUOUS')
    const counts=stats[repo]={files:0,text:0,binary:0,large:0,other:0,bytes:0}
    readers.set(repo,{repo,commit,cwd,counts,dirs:normalizeDirs(includeDirs),queue:Promise.resolve()})
  }
  function start(pin,args){
    if(closed)fail('CLOSED')
    const child=spawn('/usr/bin/git',[...flags,...args],{cwd:pin.cwd,env,stdio:['pipe','pipe','ignore']})
    children.add(child)
    child.stdin.on('error',()=>child.kill())
    const done=new Promise(resolve=>{
      child.once('error',()=>resolve(false))
      child.once('close',code=>{children.delete(child);resolve(code===0)})
    })
    return {child,done}
  }
  async function list(pin){
    const tree=new Map()
    const {child,done}=start(pin,['ls-tree','--full-tree','-rlz',pin.commit,'--',...pin.dirs.map(d=>d+'/')])
    child.stdin.end()
    let carry=Buffer.alloc(0)
    try{
      for await(const data of child.stdout){
        const buf=carry.length?Buffer.concat([carry,data]):data
        let pos=0,end
        while((end=buf.indexOf(0,pos))>=0){
          const row=buf.subarray(pos,end)
          pos=end+1
          let value
          try{value=utf8.decode(row)}catch{pin.counts.other++;continue}
          const match=/^100(?:644|755) blob ([a-f0-9]+) +(\d+)\t(.+)$/u.exec(value)
          if(!match||!oid.test(match[1])||/[\\\p{Cc}]/u.test(match[3])||
            match[3].split('/').some(s=>!s||s==='.'||s==='..')){pin.counts.other++;continue}
          const [,hash,n,path]=match
          if(tree.has(path))fail('STALE')
          const bytes=Number(n)
          tree.set(path,{hash,bytes})
          pin.counts.files++
          if(bytes>MAX_FILE)pin.counts.large++
        }
        carry=buf.subarray(pos)
        if(carry.length>1024*1024)fail('LIMIT')
      }
      if(!await done||carry.length)fail('STALE')
      return tree
    }finally{if(child.exitCode===null)child.kill()}
  }
  function manifest(pin){return pin.tree??=list(pin)}

  // One binary-safe stream per repo. All reads (including validation during
  // iteration) share the same serial queue, but no lock spans a yield.
  function batch(pin){
    const {child}=start(pin,['cat-file','--batch'])
    const iterator=child.stdout[Symbol.asyncIterator]()
    let chunk=Buffer.alloc(0)
    async function take(length){
      const result=Buffer.allocUnsafe(length)
      let written=0
      while(written<length){
        if(!chunk.length){
          const part=await iterator.next()
          if(part.done)fail('UNAVAILABLE')
          chunk=part.value
        }
        const n=Math.min(length-written,chunk.length)
        chunk.copy(result,written,0,n)
        written+=n
        chunk=chunk.subarray(n)
      }
      return result
    }
    return async({hash,bytes})=>{
      const header=hash+' blob '+bytes+'\n'
      try{
        if(child.stdin.destroyed)fail('CLOSED')
        child.stdin.write(hash+'\n')
        if((await take(header.length)).toString('ascii')!==header)fail('STALE')
        const body=await take(bytes)
        if((await take(1))[0]!==10)fail('STALE')
        return body
      }catch(error){
        child.kill()
        pin.batch=undefined
        throw error
      }
    }
  }
  function load(pin,row){
    if(closed)fail('CLOSED')
    if(row.bytes>MAX_FILE)fail('LIMIT')
    const pending=pin.queue.then(async()=>{
      if(closed)fail('CLOSED')
      if(row.binary)fail('BINARY')
      const key=pin.repo+'\0'+row.hash
      let value=cache.get(key)
      if(value)cache.delete(key)
      else{
        const raw=await (pin.batch??=batch(pin))(row)
        let text
        if(!raw.includes(0))try{text=utf8.decode(raw)}catch{/* non-UTF-8 */}
        if(text===undefined){
          row.binary=true
          pin.counts.binary++
          fail('BINARY')
        }
        value={text,cost:256+2*text.length}
        total+=value.cost
        while(total>MAX_CACHE&&cache.size){
          const old=cache.keys().next().value
          total-=cache.get(old).cost
          cache.delete(old)
        }
      }
      cache.set(key,value)
      if(!row.counted){
        row.counted=true
        pin.counts.text++
        pin.counts.bytes+=row.bytes
      }
      return value
    })
    pin.queue=pending.catch(()=>{})
    return pending
  }
  async function* files({excludeRepo,accept}={}){
    for(const pin of readers.values()){
      if(pin.repo===excludeRepo)continue
      for(const [path,row] of await manifest(pin)){
        if(row.binary||row.bytes>MAX_FILE||accept&&!accept(path,pin.repo))continue
        try{
          const {text}=await load(pin,row)
          yield {repo:pin.repo,commit:pin.commit,path,text}
        }catch(e){if(e.message!=='BINARY')throw e}
      }
    }
  }
  async function validate(endpoint){
    const {repo,commit,path,start,end}=endpoint
    const pin=readers.get(repo)
    if(!pin||pin.commit!==commit)fail('STALE')
    if(!Number.isSafeInteger(start)||!Number.isSafeInteger(end)||start<1||end<start)fail('BAD_FRAME')
    const row=(await manifest(pin)).get(path)
    if(!row)fail('STALE')
    const value=await load(pin,row)
    value.digest??=createHash('sha256').update(value.text).digest('hex')
    if(!value.starts){
      const offsets=[0]
      for(let i=value.text.indexOf('\n');i!==-1;i=value.text.indexOf('\n',i+1))offsets.push(i+1)
      value.starts=Uint32Array.from(offsets)
      value.cost+=value.starts.byteLength
      total+=value.starts.byteLength
    }
    if(end>value.starts.length)fail('STALE')
    const excerpt=value.text.slice(value.starts[start-1],value.starts[end]===undefined?undefined:value.starts[end]-1)
      .replace(/\r(?=\n|$)/g,'')
    if(!excerpt.trim())fail('STALE')
    return {...endpoint,digest:value.digest,excerpt}
  }
  function close(){
    closed=true
    for(const child of children){child.stdin.destroy();child.kill()}
    cache.clear()
    readers.clear()
  }
  async function read({repo,commit,path}){
    const pin=readers.get(repo)
    if(!pin||pin.commit!==commit)fail('STALE')
    const row=(await manifest(pin)).get(path)
    if(!row)fail('STALE')
    return (await load(pin,row)).text
  }
  return {files,read,validate,stats,close}
}
