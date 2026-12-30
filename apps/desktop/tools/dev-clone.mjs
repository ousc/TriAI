import {taskSignal} from './dev-task.mjs'
import {execFile} from 'node:child_process'
import {lstat,mkdtemp,readFile,realpath,rename,rm,writeFile} from 'node:fs/promises'
import {dirname,isAbsolute,join} from 'node:path'
import {safeOrigin} from './dev-origin.mjs'
import {gitCredentialEnvironment} from './dev-pulls.mjs'

const pending=new Map()
const fail=code=>{throw Error(code)}
const env={
  PATH:'/usr/bin:/bin',LC_ALL:'C',GIT_CONFIG_GLOBAL:'/dev/null',GIT_CONFIG_NOSYSTEM:'1',
  GIT_TERMINAL_PROMPT:'0',GIT_ALLOW_PROTOCOL:'https:ssh',GIT_NO_REPLACE_OBJECTS:'1',
  GIT_NO_LAZY_FETCH:'1',GIT_SSH_VARIANT:'ssh',
  GIT_SSH_COMMAND:'/usr/bin/ssh -F /dev/null -o BatchMode=yes -o StrictHostKeyChecking=yes -o ClearAllForwardings=yes -o UpdateHostKeys=no -o ConnectTimeout=20',
}
function git(cwd,args,input='',credentials={}){
  return new Promise((resolve,reject)=>{
    const child=execFile('/usr/bin/git',[
      '-c','core.hooksPath=/dev/null','-c','http.followRedirects=false',
      '-c','credential.helper=','-c','fetch.fsckObjects=true','-c','gc.auto=0',...args,
    ],{cwd,signal:taskSignal(),env:{...env,...credentials},timeout:300000,maxBuffer:32*1024*1024},(error,stdout,stderr)=>{
      if(error)reject(Error(stderr?.includes("couldn't find remote ref")?'BAD_BRANCH':'FETCH_FAILED'))
      else resolve(stdout)
    })
    child.stdin.on('error',()=>{/* git may exit before consuming the refspecs */})
    child.stdin.end(input)
  })
}
function checkedBranch(name){
  if(typeof name!=='string'||Buffer.byteLength(name)>1024||name.startsWith('-')||
    name.startsWith('refs/')||name==='HEAD'||name==='@'||name.endsWith('.')||
    name.includes('..')||name.includes('@{')||/[\p{Cc} ~^:?*\[\\]/u.test(name)||
    name.split('/').some(s=>!s||s.startsWith('.')||s.endsWith('.lock')))fail('BAD_BRANCH')
  return name
}
export async function fetchHeads(repo,origin,requested,session){
  let defaultBranch
  if(requested.includes('')){
    const result=await git(repo,['ls-remote','--symref','--',origin,'HEAD'],'',gitCredentialEnvironment(session,origin))
    defaultBranch=/^ref: refs\/heads\/([^\t\n]+)\tHEAD$/m.exec(result)?.[1]
  }
  const names=[...new Set(requested.map(name=>checkedBranch(name===''?defaultBranch:name)))]
  const refs=names.map(name=>'+refs/heads/'+name+':refs/heads/'+name+'\n').join('')
  await git(repo,['fetch','--atomic','--no-tags','--no-recurse-submodules','--no-write-fetch-head','--stdin','--',origin],refs,gitCredentialEnvironment(session,origin))
  const output=await git(repo,['for-each-ref','--format=%(objectname) %(refname:strip=2)','refs/heads'])
  const heads=new Map(output.trimEnd().split('\n').map(line=>{
    const [commit,name]=line.split(' ')
    return [name,commit]
  }))
  return names.map(name=>{
    const commit=heads.get(name)
    if(!commit||!/^(?:[a-f0-9]{40}|[a-f0-9]{64})$/.test(commit))fail('BAD_BRANCH')
    return {name,commit}
  })
}
async function materialize(url,repo,requested,session){
  const origin=safeOrigin(url)
  if(!origin)fail('BAD_ADDRESS')
  if(!Array.isArray(requested)||!requested.length)fail('BAD_BRANCH')
  for(const name of requested)if(name!=='')checkedBranch(name)
  const parent=dirname(repo)
  if(!isAbsolute(repo)||await realpath(parent)!==parent)fail('STORAGE_UNAVAILABLE')
  // A byte-exact, self-contained config also excludes includes, url rewrites,
  // remote helpers, hooks and local proxy/credential commands on reuse.
  const config='[core]\n\trepositoryformatversion = 0\n\tbare = true\n[remote "origin"]\n\turl = '+origin+'\n'
  const existing=await lstat(repo).catch(e=>{if(e.code!=='ENOENT')throw e})
  if(existing){
    if(!existing.isDirectory()||await realpath(repo)!==repo)fail('STORAGE_UNAVAILABLE')
    const file=join(repo,'config')
    if(!(await lstat(file)).isFile()||await readFile(file,'utf8')!==config)fail('STORAGE_UNAVAILABLE')
    return {url,branches:await fetchHeads(repo,origin,requested,session)}
  }
  const stage=await mkdtemp(join(parent,'.fetch-'))
  try{
    await git(stage,['init','--quiet','--bare','--template='])
    await writeFile(join(stage,'config'),config,{mode:0o600})
    const branches=await fetchHeads(stage,origin,requested,session)
    await git(stage,['symbolic-ref','HEAD','refs/heads/'+branches[0].name])
    await rename(stage,repo)
    return {url,branches}
  }finally{await rm(stage,{recursive:true,force:true})}
}

export async function clone(url,repo,branches,session){
  const previous=pending.get(repo)??Promise.resolve()
  const job=previous.catch(()=>{}).then(()=>materialize(url,repo,branches,session))
  pending.set(repo,job)
  try{return await job}
  catch(e){
    if(['BAD_ADDRESS','BAD_BRANCH','FETCH_FAILED'].includes(e.message))throw e
    fail('STORAGE_UNAVAILABLE')
  }finally{if(pending.get(repo)===job)pending.delete(repo)}
}
