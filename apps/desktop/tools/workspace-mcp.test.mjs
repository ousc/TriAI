import {test} from 'node:test'
import assert from 'node:assert/strict'
import {mkdtempSync,rmSync} from 'node:fs'
import {tmpdir} from 'node:os'
import {join} from 'node:path'
import {Readable} from 'node:stream'
import {mcp} from './workspace-mcp.mjs'
test('MCP one-time enrollment, live grants, discovery, limits and revocation',async t=>{
 const root=mkdtempSync(join(tmpdir(),'triai-mcp-'))
 t.after(()=>rmSync(root,{recursive:true,force:true}))
 const repositories=['a','b'].map(name=>({repoId:name,name,url:name,branches:[{name:'main',commit:'c'}]}))
 const admin={id:'me',admin:true}
 let grant=true,block
 const server=mcp({root,port:4321,allowed:id=>id==='me'&&grant,catalog:async()=>repositories,execute:async(_,op,args,rows)=>{
  if(block)await block
  return rows.map(r=>[r.name,r.includeDirs])
 }})
 const manage=(op,data={})=>server.manage(admin,{client:'codex',op,...data})
 assert.equal((await manage('settings')).origin,'http://localhost:4321')
 await assert.rejects(server.manage({id:'me',admin:false},{op:'settings'}),/PERMISSION/)
 await manage('domain',{origin:'https://example.org'})
 const input={name:'test',ids:['a'],rpm:1,parallel:1}
 const {issued:{id,code}}=await manage('create',input)
 const key=async()=>(await manage('list')).keys[0]
 const send=async(token,method)=>{
  const req=Readable.from([Buffer.from(JSON.stringify({id:1,jsonrpc:'2.0',method,params:{name:'triai_repositories'}}))])
  Object.assign(req,{method:'POST',url:method?'/mcp':'/mcp/enroll',headers:{authorization:'Bearer '+token}})
  const res={setHeader(){},end(body){this.body=body&&JSON.parse(body)}}
  await server.serve(req,res)
  return res
 }
 const token=(await send(code)).body.token
 assert.equal((await send(code)).statusCode,401)
 assert.equal((await key()).discovered,null)
 await send(token,'initialize')
 await send(token,'tools/list')
 assert((await key()).discovered)
 const read=async()=>JSON.parse((await send(token,'tools/call')).body.result.content[0].text)
 assert.deepEqual(await read(),[['a',[]]])
 assert.equal((await send(token,'tools/call')).statusCode,429)
 assert.equal((await key()).calls,1)
 assert.equal((await key()).limited,1)
 repositories[1].includeDirs=['src']
 await manage('edit',{...input,id,ids:['b'],rpm:0})
 repositories[1].includeDirs=[]
 assert.deepEqual(await read(),[['b',['src']]])
 let done
 block=new Promise(resolve=>{done=resolve})
 const inflight=send(token,'tools/call')
 await new Promise(resolve=>setImmediate(resolve))
 assert.equal((await send(token,'tools/call')).statusCode,429)
 grant=false
 done()
 assert.equal((await inflight).statusCode,403)
 assert.equal((await send(token,'tools/list')).statusCode,401)
 grant=true
 await assert.rejects(manage('issue',{id}),/STALE/)
 const first=await manage('rotate',{id})
 const second=await manage('rotate',{id})
 assert.equal((await send(first.issued.code)).statusCode,401)
 assert.equal((await send(token,'tools/list')).statusCode,200)
 const replacement=(await send(second.issued.code)).body.token
 assert.equal((await send(token,'tools/list')).statusCode,401)
 assert.equal((await key()).initialized,null)
 assert.equal((await send(replacement,'initialize')).statusCode,200)
 assert.equal((await key()).scope[0].name,'b')
 await manage('revoke',{id})
 assert.equal((await send(replacement,'tools/list')).statusCode,401)
 assert.equal((await send(token,'tools/list')).statusCode,401)
 assert.equal((await key()).calls,3)
 await manage('delete',{id})
 assert.equal(await key(),undefined)
})
