import {evidence} from './dev-evidence.mjs'
import {bundle} from './dev-bundle.mjs'
import {acpTurn,disposeTurns} from './dev-acp-turn.mjs'
import {source,indexJobs,restoreGrants} from './dev-source.mjs'
import {related} from './dev-related.mjs'
import {sync} from './dev-sync.mjs'
import {storage} from './dev-storage.mjs'
import {randomBytes} from 'node:crypto'
import {inspectAgent} from './dev-acp.mjs'
import {pulls,disposePulls} from './dev-pulls.mjs'

export function localBridge(){
  return {name:'triai-local-dev',apply:'serve',configureServer(server){
    const sessions=new Map(),probes=new Map()
    const sweep=setInterval(()=>{
      for(const [key,s] of sessions)if(!s.syncActive&&!s.authorizing&&Date.now()-s.seen>3600000){disposePulls(s);disposeTurns(s);sessions.delete(key)}
    },60000)
    sweep.unref()
    server.httpServer?.once('close',()=>{clearInterval(sweep);for(const s of sessions.values()){clearTimeout(s.syncTimer);s.syncClosed=true;disposePulls(s);disposeTurns(s)}sessions.clear()})
    server.middlewares.use(async(req,res,next)=>{
      if(req.method==='GET'&&req.headers.host==='127.0.0.1:'+req.socket.localPort&&req.headers['sec-fetch-dest']==='document'&&!req.headers.cookie?.match(/(?:^|; *)triai_dev=[a-f0-9]{64}(?:;|$)/)){
        res.setHeader('Set-Cookie','triai_dev='+randomBytes(32).toString('hex')+'; HttpOnly; SameSite=Strict; Max-Age=2592000; Path=/')
      }
      if(!['/__triai/bundle','/__triai/evidence','/__triai/acp','/__triai/related','/__triai/sync','/__triai/storage','/__triai/models','/__triai/pulls','/__triai/local','/__triai/pick','/__triai/source','/__triai/usages','/__triai/coverage','/__triai/changes','/__triai/history','/__triai/open-source','/__triai/index','/__triai/authorize','/__triai/revoke'].includes(req.url))return next()
      const host='127.0.0.1:'+req.socket.localPort
      res.setHeader('Cache-Control','no-store')
      res.setHeader('Content-Type','application/json')
      if(req.method!=='POST'||req.socket.remoteAddress!=='127.0.0.1'||req.headers.host!==host||
         req.headers.origin!=='http://'+host||req.headers['x-triai-dev']!=='1'||
         req.headers['sec-fetch-site']!=='same-origin'||req.headers['content-type']!=='application/json'){
        res.statusCode=403;res.end('{"error":"FORBIDDEN"}');return
      }
      try{
        const limit=req.url==='/__triai/bundle'?16*1024*1024:req.url==='/__triai/acp'?4*1024*1024:2097152
        let raw='',size=0
        req.setEncoding('utf8')
        for await(const chunk of req){raw+=chunk;size+=Buffer.byteLength(chunk);if(size>limit)throw Error('BAD_FRAME')}
        const args=JSON.parse(raw)
        let result
        if(req.url.endsWith('/storage'))result=await storage(args)
        else if(req.url.endsWith('/models')){
          const id=args.provider
          if(!probes.has(id))probes.set(id,inspectAgent(id).finally(()=>probes.delete(id)))
          result=await probes.get(id)
        }else{
          const cookie=req.headers.cookie?.match(/(?:^|; *)triai_dev=([a-f0-9]{64})(?:;|$)/)?.[1]
          let session=sessions.get(cookie)
          if(!session){
            const key=cookie||randomBytes(32).toString('hex')
            session={};sessions.set(key,session);session.ready=restoreGrants(session,key).then(async()=>{
              // A schedule file failure must not make unrelated repository reads unavailable.
              if(!session.syncClosed)await sync(session,{op:'list'}).catch(()=>{})
            })
            res.setHeader('Set-Cookie','triai_dev='+key+'; HttpOnly; SameSite=Strict; Max-Age=2592000; Path=/')
          }
          session.seen=Date.now();await session.ready
          const op=req.url.split('/').pop()
          if(op==='bundle')return await bundle(session,args,res)
          if(op==='evidence')result=await evidence(session,args)
          else if(op==='acp')result=await acpTurn(session,args)
          else if(op==='index')result=await indexJobs(session,args)
          else if(op==='pulls')result=await pulls(session,args)
          else if(op==='related')result=await related(session,args)
          else if(op==='sync')result=await sync(session,args)
          else{
            result=await source(session,op,args)
            if(op==='revoke')await sync(session,{op:'prune'})
          }
        }
        res.end(JSON.stringify({result}))
      }catch(e){
        if(res.headersSent||res.destroyed){res.destroy();return}
        res.end(JSON.stringify({error:/^[A-Z_]{2,32}$/.test(e.message)?e.message:'UNAVAILABLE'}))
      }
    })
  }}
}
