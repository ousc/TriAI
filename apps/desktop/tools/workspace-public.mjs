// Read-only projection of an explicitly configured production snapshot.
// No client value is ever used as a filesystem path.
import {createHash} from 'node:crypto'
import {createReadStream} from 'node:fs'
import {open,readFile,lstat} from 'node:fs/promises'
import {join} from 'node:path'
import {createInterface} from 'node:readline'
import {DatabaseSync} from 'node:sqlite'

import {image} from './source-image.mjs'
import {normalizeDirs} from './dev-scope.mjs'
import {safeOrigin} from './dev-origin.mjs'
import * as syntax from '../src/pages/documents/sourceTargets.ts'

const fail=reason=>{throw Error(reason)}
const sha=bytes=>createHash('sha256').update(bytes).digest('hex')
const decoder=new TextDecoder('utf8',{fatal:true,ignoreBOM:true})
const validPath=p=>typeof p==='string'&&!/[\\\p{Cc}]/u.test(p)&&p.split('/').every(v=>v&&v!=='.'&&v!=='..')

export async function openPublic(dir){
 for(const name of ['snapshot.json','catalog.jsonl','inputs.bin'])
  if(!(await lstat(join(dir,name))).isFile())fail('BAD_SNAPSHOT')
 const manifest=await readFile(join(dir,'snapshot.json'))
 if(process.env.TRIAI_PUBLIC_SNAPSHOT_SHA256&&sha(manifest)!==process.env.TRIAI_PUBLIC_SNAPSHOT_SHA256)fail('BAD_SNAPSHOT')
 const snapshot=JSON.parse(manifest)
 const repositories=snapshot.repositories.map(({repo:name,commit,branch,url,scope,schedule})=>{
  const origin=safeOrigin(url),dirs=normalizeDirs(scope)
  if(!origin?.startsWith('https://')||!validPath(name)||name.includes('/')||
     !/^[a-f0-9]{40}(?:[a-f0-9]{24})?$/.test(commit)||!branch)fail('BAD_SNAPSHOT')
  return {name,repoId:sha('public\0'+origin),url:origin,origin,branches:[{name:branch,commit,schedule}],
   shared:true,...(dirs.length?{includeDirs:dirs}:{})}
 })
 const scopes=new Map(repositories.map(r=>[r.name,r.includeDirs]))
 const pins=new Map(repositories.map(r=>[r.name,r.branches[0].commit]))
 if(!pins.size||pins.size!==repositories.length)fail('BAD_SNAPSHOT')
 const db=new DatabaseSync(':memory:')
 const data=await open(join(dir,'inputs.bin'),'r')
 try{
  const size=(await data.stat()).size
  db.exec('CREATE TABLE files(repo TEXT,path TEXT,pos INTEGER,len INTEGER,hash TEXT,role TEXT,PRIMARY KEY(repo,path)) WITHOUT ROWID;BEGIN')
  const insert=db.prepare('INSERT INTO files VALUES (?,?,?,?,?,?)')
  const hash=createHash('sha256'),stream=createReadStream(join(dir,'catalog.jsonl'))
  stream.on('data',chunk=>hash.update(chunk))
  for await(const line of createInterface({input:stream,crlfDelay:Infinity})){
   const {file:{repo,commit,path},role,offset,size:len,hash:digest}=JSON.parse(line)
   if(!pins.has(repo)||pins.get(repo)!==commit)fail('BAD_SNAPSHOT')
   if(!['source','document','binary'].includes(role)||!validPath(path))continue
   if(scopes.get(repo)&&!scopes.get(repo).some(dir=>path.startsWith(dir+'/')))continue
   if(![offset,len].every(v=>Number.isSafeInteger(v)&&v>=0)||offset+len>size||!/^[a-f0-9]{64}$/.test(digest))fail('BAD_SNAPSHOT')
   insert.run(repo,path,offset,len,digest,role)
  }
  if(hash.digest('hex')!==snapshot.catalog)fail('BAD_SNAPSHOT')
  db.exec('COMMIT;PRAGMA query_only=ON')
 }catch(e){db.close();await data.close();throw e}
 const files=db.prepare('SELECT path FROM files WHERE repo=? ORDER BY path')
 const lookup=db.prepare('SELECT pos,len,hash FROM files WHERE repo=? AND path=?')
 const count=db.prepare('SELECT count(*) AS total FROM files WHERE repo=?')
 async function bytes({repo,commit,path}){
  if(!pins.has(repo)||pins.get(repo)!==commit||!validPath(path))fail('FORBIDDEN')
  const row=lookup.get(repo,path)
  if(!row)fail('STALE')
  const buffer=Buffer.allocUnsafe(row.len)
  for(let n=0;n<row.len;){
   const {bytesRead}=await data.read(buffer,n,row.len-n,row.pos+n)
   if(!bytesRead)fail('STALE')
   n+=bytesRead
  }
  if(sha(buffer)!==row.hash)fail('STALE')
  return buffer
 }
 async function read(input){
  const {path,commit}=input,raw=await bytes(input)
  if(raw.includes(0))fail('BINARY')
  try{return {path,commit,digest:sha(raw),body:decoder.decode(raw)}}catch{fail('BINARY')}
 }
 async function source(args){
  const {name:repo,commit,path}=args
  if(!pins.has(repo)||pins.get(repo)!==commit||args.compare&&args.compare!==commit)fail('STALE')
  if(path===null)return {commit,files:files.all(repo).map(row=>row.path)}
  const raw=await bytes({repo,commit,path}),mime=image(raw)
  if(mime)return {path,commit,body:'',image:'data:image/'+mime+';base64,'+raw.toString('base64')}
  let body
  if(raw.includes(0))fail('BINARY')
  try{body=decoder.decode(raw)}catch{fail('BINARY')}
  const digest=sha(raw)
  if(args.preview===true)return {path,commit,digest,body,deferred:true}

  const symbols=syntax.isSourcePath(path)?syntax.symbolOccurrences(path,body)
   .filter(r=>r.kind!=='occurrence').map(({name:symbol,line,column,kind})=>({symbol,line,column,kind,indexed:false})):[]
  return {path,commit,digest,symbols,...(args.symbolsOnly?{}:{body})}
 }
 async function search({repo,query},allowed=repositories){
  if(typeof query!=='string'||!query.trim()||query.length>200||/\p{Cc}/u.test(query))fail('BAD_FRAME')
  const selected=allowed.filter(r=>repo===undefined||r.name===repo)
  if(!selected.length)fail('FORBIDDEN')
  const items=[],deadline=Date.now()+3000
  let partial=false,budget=7600
  for(const {name,branches} of selected){
   const commit=branches[0].commit
   const rows=db.prepare("SELECT path FROM files WHERE repo=? AND role IN ('source','document') ORDER BY role,path")
   for(const {path} of rows.iterate(name)){
    if(Date.now()>=deadline)return {items,partial:true}
    const raw=await bytes({repo:name,commit,path}).catch(e=>{if(e.message!=='LIMIT')throw e;partial=true})
    if(!raw?.includes(query))continue
    const lines=decoder.decode(raw).split('\n')
    for(let i=0;i<lines.length;i++){
     const at=lines[i].indexOf(query)
     if(at<0)continue
     const item={repo:name,commit,path,start:i+1,end:i+1,text:lines[i].slice(Math.max(0,at-80),at+280)}
     budget-=JSON.stringify(item).length+1
     if(budget<0)return {items,partial:true}
     items.push(item)
    }
   }
  }
  return {items,partial}
 }
 return {repositories,source,read,search,
  plans:repositories.flatMap(r=>r.branches.filter(b=>b.schedule).map(b=>({name:r.name,url:r.url,branch:b.name,time:b.schedule}))),
  count:repo=>count.get(repo).total,close:()=>{db.close();return data.close()}}
}
