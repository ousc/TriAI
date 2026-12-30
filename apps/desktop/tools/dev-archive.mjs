// The host pins a granted tip. No user ref, URL, or working tree is accepted.
// Git keeps the full raw object graph (including symlink targets and gitlinks).
// LFS payloads and the contents of submodules require their own input captures.
import {execFile} from 'node:child_process'
import {promisify} from 'node:util'
import {mkdir,mkdtemp,lstat,realpath,readdir,readFile,writeFile,rename,rm} from 'node:fs/promises'
import {join,isAbsolute,resolve} from 'node:path'
import {pathToFileURL} from 'node:url'

const run=promisify(execFile)
const oid=/^(?:[a-f0-9]{40}|[a-f0-9]{64})$/
// Vite can reload this module while a previous request is still validating.
// Share in-flight checks only. Later reads must verify the archive again.
const checking=process[Symbol.for('triai.dev.archive.verify.v1')]??=new Map()
const pending=new Map()
const requireValid=value=>{if(!value)throw Error('ARCHIVE_INCOMPLETE')}
const ref=commit=>'refs/triai/'+commit
const config=commit=>'[core]\n\tbare = true\n\trepositoryformatversion = '+(commit.length===40?'0\n':'1\n[extensions]\n\tobjectFormat = sha256\n')

async function git(cwd,...args){
  const env={PATH:'/usr/bin:/bin',GIT_ALLOW_PROTOCOL:'file',GIT_CONFIG_GLOBAL:'/dev/null',
    GIT_CONFIG_NOSYSTEM:'1',GIT_TERMINAL_PROMPT:'0',GIT_NO_REPLACE_OBJECTS:'1',GIT_NO_LAZY_FETCH:'1'}
  const {stdout}=await run('/usr/bin/git',['-c','core.hooksPath=/dev/null','-c','gc.auto=0',
    '-c','fetch.writeCommitGraph=false','-c','fetch.unpackLimit=1','-c','fetch.fsckObjects=true',
    ...args],{cwd,env,timeout:['fetch','fsck'].includes(args[0])?1800000:300000,maxBuffer:8*1024*1024})
  return stdout.trim()
}
function location(dir,commit){
  requireValid(typeof commit==='string'&&oid.test(commit)&&isAbsolute(dir)&&resolve(dir)===dir)
  return join(dir,'history.git')
}
async function create(dir,store,commit){
  await mkdir(dir,{recursive:true,mode:0o700})
  requireValid(await realpath(dir)===dir)
  if(await lstat(store).catch(e=>{if(e.code!=='ENOENT')throw e}))return
  const tmp=await mkdtemp(join(dir,'.history-'))
  try{
    await mkdir(join(tmp,'objects','pack'),{recursive:true,mode:0o700})
    await mkdir(join(tmp,'refs','triai'),{recursive:true,mode:0o700})
    await writeFile(join(tmp,'config'),config(commit),{mode:0o600})
    await writeFile(join(tmp,'HEAD'),'ref: '+ref(commit)+'\n',{mode:0o600})
    await rename(tmp,store).catch(e=>{if(!['EEXIST','ENOTEMPTY'].includes(e.code))throw e})
  }finally{await rm(tmp,{recursive:true,force:true})}
}
async function plain(path){
  const st=await lstat(path)
  requireValid(st.isFile()&&st.nlink===1)
}
async function validate(store,commit){
  requireValid(await realpath(store)===store)
  for(const name of ['config','HEAD'])await plain(join(store,name))
  requireValid(await readFile(join(store,'config'),'utf8')===config(commit))
  const head=await readFile(join(store,'HEAD'),'utf8')
  requireValid(/^ref: refs\/triai\/[a-f0-9]+\n$/.test(head)&&oid.test(head.slice(16,-1)))
  for(const name of ['objects','objects/pack','refs','refs/triai']){
    const path=join(store,name)
    requireValid(await realpath(path)===path)
  }
  // Never accept an alternate object store, grafts, a shallow boundary, or
  // partial-clone promisor packs as proof of a self-contained archive.
  for(const name of ['objects/info/alternates','objects/info/http-alternates','info/grafts','shallow','commondir']){
    requireValid(!await lstat(join(store,name)).catch(e=>{if(e.code!=='ENOENT')throw e}))
  }
  const packs=join(store,'objects','pack')
  for(const name of await readdir(packs)){
    requireValid(!name.endsWith('.promisor'))
    if(name.endsWith('.idx')||name.endsWith('.pack'))await plain(join(packs,name))
  }
}
async function verify(store,commit){
  const key=JSON.stringify([store,commit])
  if(checking.has(key))return checking.get(key)
  const work=verifyObjects(store,commit)
  checking.set(key,work)
  try{return await work}finally{checking.delete(key)}
}
async function verifyObjects(store,commit){
  requireValid(await git(store,'cat-file','-t',commit)==='commit')
  await git(store,'fsck','--full','--no-reflogs','--no-dangling','--no-progress',commit)
}
async function checkRef(store,commit){
  const path=join(store,ref(commit))
  try{await plain(path)}catch(e){if(e.code==='ENOENT')return false;throw e}
  requireValid(await readFile(path,'utf8')===commit+'\n')
  return true
}
export async function openArchive({dir,commit}){
  try{
    const store=location(dir,commit)
    await validate(store,commit)
    requireValid(await checkRef(store,commit))
    await verify(store,commit)
    return store
  }catch{throw Error('ARCHIVE_INCOMPLETE')}
}
// Concurrent readers of the same managed repository share one verification.
// No success is memoized after it finishes: reopening must still detect damage.
const inFlight=new Map()
export async function ensureArchive(input){
 const {repo,dir,commit}=input
 const key=JSON.stringify([repo,dir,commit])
 if(inFlight.has(key))return inFlight.get(key)
 const result=capture(input).finally(()=>inFlight.delete(key))
 inFlight.set(key,result)
 return result
}
async function capture({repo,dir,commit}){
  const store=location(dir,commit)
  const work=(pending.get(store)??Promise.resolve()).catch(()=>{}).then(async()=>{
    await create(dir,store,commit)
    await validate(store,commit)
    if(await checkRef(store,commit)){
      await verify(store,commit)
      return store
    }
    requireValid(isAbsolute(repo)&&await realpath(repo)===repo&&repo!==store)
    requireValid(await git(repo,'rev-parse','--is-shallow-repository')==='false')
    requireValid(await git(repo,'cat-file','-t',commit)==='commit')
    // The file transport negotiates with previously captured tips, never using
    // clone-local hard links. Fetch installs objects only, without a visible ref.
    await git(store,'fetch','--quiet','--no-tags','--no-auto-maintenance','--no-write-fetch-head',
      '--no-recurse-submodules','--',pathToFileURL(repo).href,commit)
    await validate(store,commit)
    await verify(store,commit)
    await git(store,'update-ref',ref(commit),commit,'0'.repeat(commit.length)).catch(async e=>{
      if(!await checkRef(store,commit))throw e
    })
    return store
  })
  pending.set(store,work)
  try{return await work}catch{throw Error('ARCHIVE_INCOMPLETE')}
  finally{if(pending.get(store)===work)pending.delete(store)}
}
