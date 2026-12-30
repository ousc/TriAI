// HTTP transport for the same workspace used by the browser development build.
// Only the configured snapshot supplies file paths and revision identities.
import {createServer} from 'node:http'
import {createHash} from 'node:crypto'
import {createReadStream} from 'node:fs'
import {openPublic} from './workspace-public.mjs'
import {load,query} from './workspace-atlas.mjs'

const [dir,file,digest,port]=process.argv.slice(2)
const hash=createHash('sha256')
for await(const chunk of createReadStream(file))hash.update(chunk)
if(hash.digest('hex')!==digest)throw Error('BAD_ATLAS')
const [store,data]=await Promise.all([openPublic(dir),load(file)])
const {repositories,read,search}=store
if(data.repositories.length!==repositories.length)throw Error('STALE')
const jobs=repositories.map(({name,url,branches:[{name:branch,commit}]})=>{
 const pin=data.repositories.find(r=>r.repo===name&&r.commit===commit)
 if(!pin)throw Error('STALE')
 return {name,url,branch,commit,id:name+'@'+commit,status:'done',step:'已索引',files:pin.files.length}
})

async function dispatch(op,args){
 switch(op){
  case 'sync':
   if(args.op==='list')return store.plans
   break
  case 'models':
  case 'acp':throw Error('MISSING_TOOL')
  case 'local': return repositories
  case 'index': if(!args.add&&!args.action)return jobs
    break
  case 'source': return store.source(args)
  case 'coverage': {
   const pin=jobs.find(r=>r.name===args.name&&r.commit===args.commit)
   if(!pin)throw Error('STALE')
   return {remote:pin.url,navigationCommit:pin.commit}
  }
  case 'evidence':
   if(args.op==='search')return search(args)
   return query({file,op,args,repositories,read,search})
  case 'related':
  case 'usages':return query({file,op,args,repositories,read,search})
 }
 throw Error('UNAVAILABLE')
}

createServer(async(req,res)=>{
 res.setHeader('Content-Type','application/json; charset=utf-8')
 res.setHeader('Cache-Control','no-store')
 try{
  const match=/^\/__triai\/([a-z-]+)$/.exec(req.url)
  if(!match||req.method!=='POST'||req.headers['x-triai-dev']!=='1')throw Error('FORBIDDEN')
  const chunks=[]
  for await(const chunk of req)chunks.push(chunk)
  const args=JSON.parse(Buffer.concat(chunks).toString('utf8'))
  if(!args||typeof args!=='object'||Array.isArray(args))throw Error('BAD_FRAME')
  const result=await dispatch(match[1],args)
  res.end(JSON.stringify({result}))
 }catch(e){
  const error=/^[A-Z_]+$/.test(e.message)?e.message:'UNAVAILABLE'
  res.statusCode=error==='UNAVAILABLE'?503:400
  res.end(JSON.stringify({error}))
 }
}).listen(Number(port),'127.0.0.1',()=>console.log('TriAI',data.release,jobs.length))
