// Same preferences file and managed root as triai_storage. Existing grants
// retain their absolute mirror paths when the default for new imports changes.
import {execFile} from 'node:child_process'
import {randomUUID} from 'node:crypto'
import {access,lstat,mkdir,open,readFile,realpath,rename,unlink} from 'node:fs/promises'
import {constants} from 'node:fs'
import {homedir} from 'node:os'
import {basename,dirname,isAbsolute,join} from 'node:path'
import {promisify} from 'node:util'

const run=promisify(execFile)
const data=join(homedir(),'Library/Application Support/com.ousc.triai')
const prefs=join(data,'storage-preferences')
const file=join(prefs,'repositories.json')
const leaf='triAI Repositories'
const location=parent=>parent===null?join(data,'repositories'):join(parent,leaf)
const unavailable=()=>{throw Error('STORAGE_UNAVAILABLE')}
let busy=false

async function preference(){
 try{
  const meta=await lstat(file)
  if(!meta.isFile()||meta.size>32768)unavailable()
  const parent=JSON.parse(await readFile(file,'utf8'))
  if(parent!==null&&(typeof parent!=='string'||!isAbsolute(parent)))unavailable()
  return parent
 }catch(e){
  if(e.code==='ENOENT')return null
  unavailable()
 }
}
async function privateDirectory(path){
 try{await mkdir(path,{mode:0o700})}catch(e){if(e.code!=='EEXIST')throw e}
 const meta=await lstat(path)
 if(!meta.isDirectory()||meta.uid!==process.getuid()||(meta.mode&0o077)||await realpath(path)!==path)unavailable()
 await access(path,constants.W_OK|constants.X_OK)
}
async function outsideGit(path){
 try{await lstat(join(path,'.git'))}catch(e){if(e.code==='ENOENT')return;throw e}
 throw Error('INSIDE_REPOSITORY')
}
async function prepare(parent){
 // Do not recreate a disconnected drive or follow a replacement symlink.
 if(parent!==null){
  if(await realpath(parent)!==parent)unavailable()
  for(let p=parent;;p=dirname(p)){
   await outsideGit(p)
   if(p===dirname(p))break
  }
 }else await mkdir(data,{recursive:true,mode:0o700})
 const root=location(parent)
 await privateDirectory(root)
 await outsideGit(root)
 const browser=join(root,'browser')
 await privateDirectory(browser)
 await outsideGit(browser)
 return browser
}
export async function browserBase(){
 return prepare(await preference())
}
async function persist(parent){
 await prepare(parent)
 await mkdir(data,{recursive:true,mode:0o700})
 await privateDirectory(prefs)
 const tmp=join(prefs,randomUUID()+'.tmp')
 const handle=await open(tmp,'wx',0o600)
 try{
  try{await handle.writeFile(JSON.stringify(parent));await handle.sync()}
  finally{await handle.close()}
  await rename(tmp,file)
 }finally{await unlink(tmp).catch(()=>{})}
}
async function choose(){
 const script='try\nreturn POSIX path of (choose folder with prompt "选择仓库缓存目录")\non error number -128\nreturn ""\nend try'
 const {stdout}=await run('/usr/bin/osascript',['-e',script],{timeout:120000})
 const path=stdout.replace(/\n$/,'')
 if(!path)return undefined
 if(!isAbsolute(path))unavailable()
 const selected=await realpath(path)
 return basename(selected)===leaf?dirname(selected):selected
}
export async function storage(args){
 if(!args||Object.keys(args).length!==1||!['status','choose','reset'].includes(args.op))throw Error('BAD_FRAME')
 const change=args.op!=='status'
 if(change&&busy)throw Error('BUSY')
 if(change)busy=true
 try{
  const next=args.op==='choose'?await choose():args.op==='reset'?null:undefined
  if(next!==undefined)await persist(next)
  const parent=next===undefined?await preference():next
  return {path:location(parent),custom:parent!==null}
 }catch(e){
  if(e.message==='INSIDE_REPOSITORY')throw e
  unavailable()
 }finally{if(change)busy=false}
}
