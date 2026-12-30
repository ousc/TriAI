import {mcp} from './workspace-mcp.mjs'
import {createServer} from 'node:http'
import {openPublic} from './workspace-public.mjs'
import {openStore} from './workspace-store.mjs'
import {query} from './workspace-atlas.mjs'
import {accounts,requireRights} from './workspace-auth.mjs'
import {current,resume} from './workspace-profile.mjs'
import {pulls,receiveCallback} from './dev-pulls.mjs'
import {inspectAgent} from './dev-acp.mjs'
import {acpTurn} from './dev-acp-turn.mjs'
import {source} from './dev-source.mjs'
import {related} from './dev-related.mjs'
import {evidence,excerpt} from './dev-evidence.mjs'
import {bundle} from './dev-bundle.mjs'

const [dir,file,digest,port]=process.argv.slice(2)
const index=await openStore(file,digest)
const store=await openPublic(dir,index)
if(index.repositories.length!==store.repositories.length||store.repositories.some(r=>
 !index.repositories.some(p=>p.repo===r.name&&p.commit===r.branches[0].commit)))throw Error('STALE')
const users=accounts(process.env.TRIAI_STATE)
await resume(store,index,users.allowed)

async function dispatch(session,op,args){
 switch(op){
  case 'local':return session.catalog(args)
  case 'sync':return session.schedule(args)
  case 'index':return session.jobsFor(args)
  case 'storage':return session.storage(args)
  case 'authorize':return session.authorize(args)
  case 'revoke':return session.remove(args)
  case 'pulls':return pulls(session,args,users.oauthClients())
  case 'models':return inspectAgent(args.provider)
  case 'acp':return acpTurn(session,args)
 }
 const repositories=session.base()
 const search=args=>store.search(args,repositories)
 if(op==='evidence'&&args.op==='search'){
  const base=repositories.some(r=>!args.repo||args.repo===r.name)
  const local=[...session.local.values()].some(r=>!args.repo||args.repo===r.item.name)
  if(!base)return evidence(session,args)
  if(!local)return search(args)
  const [a,b]=await Promise.all([search(args),evidence(session,args)])
  return {items:[...a.items,...b.items],partial:a.partial||b.partial}
 }
 const item=session.snapshot({...args,name:args.name??args.repo})
 const pinned=item?.branches.some(b=>b.commit===args.commit)
 if(op==='evidence'&&pinned&&['read','locate'].includes(args.op)){
  if(item.includeDirs?.length&&!item.includeDirs.some(dir=>args.path.startsWith(dir+'/')))throw Error('FORBIDDEN')
  const raw=await store.bytes(args)
  if(raw.includes(0))throw Error('BINARY')
  return excerpt(args,raw)
 }
 if(op==='evidence'&&args.op==='atlas'&&args.pins?.length&&!args.pins.some(p=>repositories.some(r=>r.name===p.name&&r.branches.some(b=>b.commit===p.commit))))return evidence(session,args)
 if(op==='source'&&pinned&&!args.compare)return store.source(args,item.includeDirs)
 if(op==='coverage'&&pinned)return {remote:item.url,navigationCommit:args.commit}
 if(op==='evidence'&&args.op==='atlas'||pinned&&['usages','related','evidence'].includes(op)){
  return query({index,op,args,repositories,read:store.read,search})
 }
 if(op==='evidence')return evidence(session,args)
 if(op==='related')return related(session,args)
 if(['source','changes','history','coverage','usages'].includes(op)){
  if(pinned&&(args.compare||['changes','history'].includes(op))){
   return source(await session.historyFor({...item,branch:args.branch}),op,args)
  }
  return source(session,op,args)
 }
 throw Error('UNAVAILABLE')
}

async function workspace(id){
 const session=await current(id,store,index,users.allowed)
 session.canHost=()=>users.allowed(id,'read')&&users.allowed(id,'hosting')
 session.hosting=users.hosting(id)
 return session
}
const remote=mcp({
 root:process.env.TRIAI_STATE,port,allowed:users.allowed,
 catalog:async id=>(await workspace(id)).catalog({}),
 async execute(id,op,args,rows){
  if(op==='repositories')return rows.map(({name,branches,includeDirs})=>({repo:name,branches,includeDirs}))
  const matches=rows.filter(r=>r.name===args.repo&&r.branches.some(b=>b.commit===args.commit))
  if(matches.length!==1)throw Error('FORBIDDEN')
  const [row]=matches
  const session=await workspace(id)
  const {name,url,includeDirs=[]}=row
  const branch=row.branches.find(b=>b.commit===args.commit).name
  const input={...args,name,url,branch}
  const ok=path=>!includeDirs.length||includeDirs.some(d=>path.startsWith(d+'/'))
  if(args.path!==undefined&&!ok(args.path))throw Error('FORBIDDEN')
  const base=session.snapshot(row)
  const published=base?.branches.some(b=>b.commit===args.commit)
  if(published){
   if(op==='directory')return store.source({...input,path:null},includeDirs)
   if(op==='search')return store.search(args,[row])
   if(op==='read')return dispatch(session,'evidence',{...input,op:'read'})
   return query({index,op:op==='references'?'evidence':'usages',args:{...input,op:'discover'},
    repositories:rows.filter(r=>session.snapshot(r)?.branches.some(b=>r.branches.some(v=>v.commit===b.commit))),
    read:store.read,search:q=>store.search(q,[row])})
  }
  const local=new Map()
  for(const [key,entry] of session.local){
   const grant=rows.find(r=>r.repoId===entry.hash)
   if(grant)local.set(key,{...entry,item:grant,tree:undefined})
  }
  const view={local}
  if(op==='directory')return source(view,'source',{...input,path:null})
  if(op==='usages')return source(view,'usages',input)
  if(op==='references')return evidence(view,{...input,op:'discover'})
  return evidence(view,{...input,op})
 }
})
createServer(async(req,res)=>{
 res.setHeader('Content-Type','application/json; charset=utf-8')
 res.setHeader('Cache-Control','no-store')
 try{
  if(req.url==='/mcp'||req.url==='/mcp/enroll')return await remote.serve(req,res)
  if(req.method==='GET'&&req.url.startsWith('/__triai/oauth/callback?'))return receiveCallback(req,res)
  const match=/^\/__triai\/([a-z-]+)$/.exec(req.url)
  if(!match||req.method!=='POST'||req.headers['x-triai-dev']!=='1'||
   req.headers.origin!==process.env.TRIAI_ORIGIN)throw Error('FORBIDDEN')
  const chunks=[]
  let size=0
  for await(const chunk of req){
   size+=chunk.length
   if(size>(match[1]==='auth'?8192:16*1024*1024))throw Error('BAD_FRAME')
   chunks.push(chunk)
  }
  const args=JSON.parse(Buffer.concat(chunks).toString('utf8'))
  if(!args||typeof args!=='object'||Array.isArray(args))throw Error('BAD_FRAME')
  const op=match[1]
  if(op==='auth')return res.end(JSON.stringify({result:await users.auth(req,res,args)}))
  const actor=users.signed(req)
  if(!actor)throw Error('SESSION_REQUIRED')
  if(op==='users')return res.end(JSON.stringify({result:users.manage(actor,args)}))
  requireRights(actor,op,args)
  if(op==='keys')return res.end(JSON.stringify({result:await remote.manage(actor,args)}))
  const session=await workspace(actor.id)
  if(op==='bundle')return await bundle(session,args,res)
  const result=await dispatch(session,op,args)
  res.end(JSON.stringify({result}))
 }catch(e){
  if(res.headersSent)return res.destroy()
  const error=/^[A-Z_]+$/.test(e.message)?e.message:'UNAVAILABLE'
  res.statusCode=error==='SESSION_REQUIRED'?401:error==='PERMISSION'?403:error==='UNAVAILABLE'?503:400
  res.end(JSON.stringify({error}))
 }
}).listen(Number(port),'127.0.0.1',()=>console.log('TriAI',index.release,index.repositories.length))
