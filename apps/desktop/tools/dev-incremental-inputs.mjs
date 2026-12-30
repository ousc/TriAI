import {normalizeDirs} from './dev-scope.mjs'
// Compare complete trees, not first-parent patches. The before and after
// repositories may live in different archives, and neither needs a checkout.
import {spawn} from 'node:child_process'
import {isAbsolute} from 'node:path'

const oid=/^(?:[a-f0-9]{40}|[a-f0-9]{64})$/
const env={PATH:'/usr/bin:/bin',GIT_CONFIG_GLOBAL:'/dev/null',GIT_CONFIG_NOSYSTEM:'1',
  GIT_NO_REPLACE_OBJECTS:'1',GIT_NO_LAZY_FETCH:'1',GIT_ALLOW_PROTOCOL:'',GIT_TERMINAL_PROMPT:'0',
  GIT_OPTIONAL_LOCKS:'0',LC_ALL:'C'}
const flags=['--literal-pathspecs','-c','core.hooksPath=/dev/null','-c','protocol.allow=never','-c','gc.auto=0']
const utf8=new TextDecoder('utf-8',{fatal:true,ignoreBOM:true})
const fail=code=>{throw Error(code)}
const regular=mode=>mode==='100644'||mode==='100755'
const pathOK=path=>typeof path==='string'&&!!path.trim()&&!/[\\\p{Cc}]/u.test(path)&&
  path.split('/').every(part=>part&&part!=='.'&&part!=='..')

function pinMap(pins){
  if(!Array.isArray(pins))fail('BAD_FRAME')
  const map=new Map()
  for(const pin of pins){
    const {repo,commit,cwd}=pin??{}
    if(typeof repo!=='string'||!repo.trim()||/\p{Cc}/u.test(repo)||
       typeof commit!=='string'||!oid.test(commit)||typeof cwd!=='string'||!isAbsolute(cwd))fail('BAD_FRAME')
    if(map.has(repo))fail('AMBIGUOUS')
    map.set(repo,{repo,commit,cwd,dirs:normalizeDirs(pin.includeDirs)})
  }
  return map
}

async function* git(pin,args){
  const child=spawn('/usr/bin/git',[...flags,...args],{cwd:pin.cwd,env,stdio:['ignore','pipe','ignore']})
  const done=new Promise(resolve=>{
    child.once('error',()=>resolve(false))
    child.once('close',code=>resolve(code===0))
  })
  try{
    yield* child.stdout
    if(!await done)fail('STALE')
  }finally{
    if(child.exitCode===null)child.kill()
  }
}

async function tree(pin){
  const rows=new Map()
  if(!pin)return rows
  let type=''
  for await(const chunk of git(pin,['cat-file','-t',pin.commit]))type+=chunk.toString('ascii')
  if(type.trim()!=='commit')fail('STALE')
  let carry=Buffer.alloc(0)
  for await(const chunk of git(pin,['ls-tree','--full-tree','-rz',pin.commit,'--',...pin.dirs.map(d=>d+'/')])){
    const data=carry.length?Buffer.concat([carry,chunk]):chunk
    let start=0,stop
    while((stop=data.indexOf(0,start))!==-1){
      const tab=data.indexOf(9,start)
      if(tab<start||tab>=stop)fail('STALE')
      const header=data.toString('ascii',start,tab)
      const match=/^(100644|100755|120000|160000) (blob|commit) ([a-f0-9]+)$/.exec(header)
      if(!match||match[3].length!==pin.commit.length||
        (match[1]==='160000')!==(match[2]==='commit'))fail('STALE')
      // Never collapse non-UTF-8 Git names onto a Unicode replacement character.
      let path
      try{path=utf8.decode(data.subarray(tab+1,stop))}catch{fail('UNSUPPORTED_PATH')}
      if(!path||rows.has(path))fail('STALE')
      rows.set(path,{mode:match[1],oid:match[3]})
      start=stop+1
    }
    carry=data.subarray(start)
    if(carry.length>1024*1024)fail('LIMIT')
  }
  if(carry.length)fail('STALE')
  return rows
}

export async function fileObjects(pin){
  return tree(pinMap([pin]).get(pin.repo))
}

// Unchanged endpoints establish byte identity only. A producer must still
// account for changed lookup domains, signatures, rules and other dependencies.
export async function compareInputs(beforePins,afterPins){
  const before=pinMap(beforePins),after=pinMap(afterPins)
  const changes=[],stats=Object.create(null),same=new Map()
  for(const repo of [...new Set([...before.keys(),...after.keys()])].sort()){
    const from=before.get(repo),to=after.get(repo)
    const left=await tree(from)
    const right=from&&from.cwd===to?.cwd&&from.commit===to.commit&&JSON.stringify(from.dirs)===JSON.stringify(to.dirs)?left:await tree(to)
    const counts=stats[repo]={added:0,deleted:0,modified:0,unchanged:0}
    const unchangedPaths=new Set()
    same.set(repo,unchangedPaths)
    for(const [path,old] of left){
      const next=right.get(path)
      if(next&&old.mode===next.mode&&old.oid===next.oid){
        counts.unchanged++
        if(regular(old.mode)&&pathOK(path))unchangedPaths.add(path)
        continue
      }
      const kind=next?'modified':'deleted'
      counts[kind]++
      changes.push({repo,path,kind,before:old,after:next??null})
    }
    // Moving identical bytes changes both lookup scopes; preserve both events.
    if(left!==right)for(const [path,next] of right){
      if(left.has(path))continue
      counts.added++
      changes.push({repo,path,kind:'added',before:null,after:next})
    }
  }
  function unchanged(repo,path){return same.get(repo)?.has(path)??false}
  function rebind(endpoint){
    if(!endpoint||!unchanged(endpoint.repo,endpoint.path)||
       before.get(endpoint.repo).commit!==endpoint.commit)return
    return {...endpoint,commit:after.get(endpoint.repo).commit}
  }
  return {changes,stats,unchanged,rebind}
}
