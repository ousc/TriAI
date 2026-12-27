// Linux/macOS. Real desktop decoder + triai mcp process, synthetic daemon.
// Build triai first. Run with Vitest --globals and the workspace as --root.
import { spawn } from 'node:child_process'
import { createHash } from 'node:crypto'
import { once } from 'node:events'
import { chmodSync, mkdirSync, mkdtempSync, rmSync } from 'node:fs'
import { createServer } from 'node:net'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { createInterface } from 'node:readline'
import { fileURLToPath } from 'node:url'
import { createService, type Frame } from '../../../apps/desktop/src/api/contracts'

const exe = process.env.TRIAI_TEST_EXE || fileURLToPath(new URL('../../../target/debug/triai',import.meta.url))
const digest = (s: string) => createHash('sha256').update(s).digest('hex')
const pin = { workspace:'fixture', release:'old' }
const query = { ...pin, request:{op:'select' as const,relation:'R01',args:['0',null,null],limit:1} }
const subject = {honey_id:'old-atom'}
const explanation = {...pin,subject,view:'summary' as const}

test('desktop and stdio preserve the old release through publication and stop after revocation', async () => {
  let head = pin.release
  let authorized = true
  const trace: object[] = []
  const requests = new Map<string,string>()
  let seq = 0
  function respond(side:string,{op,args,id}:Frame) {
    const release = args.release ?? head
    const cursor = op === 'query' && args.request.op === 'select' ? args.request.cursor
      : 'cursor' in args ? args.cursor : undefined
    const entry = {side,op,head,release,cursor:cursor && digest(cursor)}
    const error = (code:string) => {trace.push({...entry,error:code});return {id,error:code}}
    const success = (result:object) => {trace.push(entry);return {id,result:{workspace:pin.workspace,release,...result}}}
    if (op === 'context') return success({rule_version:'triai/1',targets:[],snapshots:['0'],changes:[]})
    if (release!==pin.release || args.workspace!==pin.workspace) return error('NO_RELEASE')
    if (op === 'explain' && args.view==='replay' && !authorized) return error('FORBIDDEN')
    const binding = JSON.stringify([side,op,release])
    if (cursor && requests.get(cursor)!==binding) return error('BAD_CURSOR')
    if (cursor) requests.delete(cursor)
    const next = () => {
      const token='token-'+String(++seq)
      requests.set(token,binding)
      return token
    }
    if (op==='query') return success({result:{op:'select',rows:[['0','0',cursor?'2':'1']],next_cursor:cursor?null:next()}})
    if (op==='explain' && args.view==='summary') return success({rule_version:'triai/1',result:{view:'summary',member:true,...subject,relation:'R01',args:['0','0','1']}})
    if (op==='explain') return success({rule_version:'triai/1',result:{view:'replay',...subject,part:0,bytes_base64:'e30=',next_cursor:next()}})
    return error('BAD_QUERY')
  }

  const root=mkdtempSync(join(tmpdir(),'tri-pin-'))
  const dir=join(root,'.triai-ipc')
  mkdirSync(dir,{mode:0o700})
  const endpoint=join(dir,'local.sock')
  let connectionId=0
  const server=createServer(socket=>{
    const peer='mcp-'+String(++connectionId)
    let data=Buffer.alloc(0)
    socket.on('error',()=>socket.destroy())
    socket.on('data',chunk=>{
      data=Buffer.concat([data,chunk])
      while(data.length>=4){
        const length=data.readUInt32BE(0)
        if(length>4*1024*1024){socket.destroy();return}
        if(data.length<4+length)return
        const request=JSON.parse(data.subarray(4,4+length).toString())
        data=data.subarray(4+length)
        const reply=request.protocol===1 ? request : respond(peer,request)
        const bytes=Buffer.from(JSON.stringify(reply))
        const size=Buffer.alloc(4)
        size.writeUInt32BE(bytes.length)
        socket.write(Buffer.concat([size,bytes]))
      }
    })
  })
  server.listen(endpoint)
  await once(server,'listening')
  chmodSync(endpoint,0o600)
  const proc=spawn(exe,['mcp'],{env:{...process.env,TRIAI_STORE:root},stdio:['pipe','pipe','inherit']})
  const lines=createInterface({input:proc.stdout})[Symbol.asyncIterator]()
  let requestId=0
  const rpc=async(method:string,params:object)=>{
    const id=++requestId
    proc.stdin.write(JSON.stringify({jsonrpc:'2.0',id,method,params})+'\n')
    const reply=JSON.parse((await lines.next()).value)
    expect(reply.id).toBe(id)
    expect(reply.error).toBeUndefined()
    return reply.result
  }
  const agent=async(op:string,args:object)=>{
    const result=await rpc('tools/call',{name:'triai_'+op,arguments:args})
    if (result.isError) throw new Error(result.content[0].text)
    return result.structuredContent
  }
  const desktop=createService({protocol:1,async send(frame){return respond('desktop',frame)}})
  try{
    await once(proc,'spawn')
    await rpc('initialize',{protocolVersion:'2025-06-18',capabilities:{},clientInfo:{name:'scenario',version:'1'}})
    proc.stdin.write(JSON.stringify({jsonrpc:'2.0',method:'notifications/initialized'})+'\n')
    const a=await desktop.call('context',{})
    expect(await agent('context',{})).toEqual(a)
    expect(a.release).toBe(pin.release)
    const first=await desktop.call('query',query)
    const peerFirst=await agent('query',query)
    if (first.result.op!=='select' || !first.result.next_cursor) throw new Error('missing next page')
    expect(peerFirst.result.rows).toEqual(first.result.rows)
    head='new'
    trace.push({event:'published',head})
    const after=(cursor:string)=>({...query,request:{...query.request,cursor}})
    const foreign={...after(peerFirst.result.next_cursor),release:'new'}
    await expect(agent('query',foreign)).rejects.toThrow('BAD_CURSOR')
    const second=await desktop.call('query',after(first.result.next_cursor))
    expect(await agent('query',after(peerFirst.result.next_cursor))).toEqual(second)
    await expect(agent('query',after(peerFirst.result.next_cursor))).rejects.toThrow('BAD_CURSOR')
    expect(second.release).toBe('old')
    expect(await agent('explain',explanation)).toEqual(await desktop.call('explain',explanation))
    const replay={...explanation,view:'replay' as const}
    const firstBytes=await desktop.call('explain',replay)
    const peerBytes=await agent('explain',replay)
    if(firstBytes.result.view!=='replay' || !firstBytes.result.next_cursor)throw new Error('missing replay cursor')
    expect(digest(peerBytes.result.bytes_base64)).toEqual(digest(firstBytes.result.bytes_base64))
    authorized=false
    trace.push({event:'revoked'})
    await expect(desktop.call('explain',{...replay,cursor:firstBytes.result.next_cursor})).rejects.toThrow('FORBIDDEN')
    await expect(agent('explain',{...replay,cursor:peerBytes.result.next_cursor})).rejects.toThrow('FORBIDDEN')
    const fresh=createService({protocol:1,async send(frame){return respond('fresh',frame)}})
    expect((await fresh.call('context',{})).release).toBe('new')
    console.log(JSON.stringify(trace))
  } finally {
    proc.stdin.end()
    proc.kill()
    server.close()
    rmSync(root,{recursive:true,force:true})
  }
},15000)
