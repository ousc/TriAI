import type {Frame} from '../api/contracts'

const version='2025-06-18'
const allowed=new Set(['context','query','search','calls','references','impact','trace','explain'])
type Connect={endpoint:string;token?:string;workspace:string;attempt:string}
type Request=Connect & {generation:string;frame:Frame;id:string}
type Result={protocolVersion?:string;serverInfo?:{name:string};capabilities?:{tools:object}
  isError?:boolean;content?:{text:string}[];structuredContent?:Record<string,unknown>}
let current:Peer|undefined

class Peer {
  readonly generation=crypto.randomUUID()
  readonly endpoint:URL
  readonly pending=new Map<string,AbortController>()
  readonly headers=new Headers({'Content-Type':'application/json',Accept:'application/json, text/event-stream'})
  release=''
  constructor(readonly attempt:string,readonly workspace:string,endpoint:string,token=''){
    const url=new URL(endpoint)
    if(!['http:','https:'].includes(url.protocol)||url.username||url.password||url.hash||url.search)throw 'BAD_FRAME'
    if(import.meta.env.MODE==='web' && url.href!==new URL('/mcp',location.href).href)throw 'FORBIDDEN'
    if(token){
      if(url.protocol==='http:'&&!['localhost','[::1]'].includes(url.hostname)&&!url.hostname.match(/^127\.\d+\.\d+\.\d+$/))throw 'FORBIDDEN'
      this.headers.set('Authorization','Bearer '+token)
    }
    this.endpoint=url
  }
  async rpc(method:string,params:object,id?:string):Promise<Result>{
    if(this!==current)throw 'CLOSED'
    const key=id??crypto.randomUUID()
    if(this.pending.has(key))throw 'DUPLICATE_REQUEST'
    const controller=new AbortController()
    this.pending.set(key,controller)
    const timeout=setTimeout(()=>controller.abort('TIMEOUT'),this.release?60000:20000)
    try{
      const response=await fetch(this.endpoint,{method:'POST',headers:this.headers,cache:'no-store',credentials:'omit',
        redirect:'error',referrerPolicy:'no-referrer',signal:controller.signal,
        body:JSON.stringify({jsonrpc:'2.0',id,method,params})})
      if(!response.ok){
        if(response.status===401)throw 'AUTH'
        if(response.status===403)throw 'FORBIDDEN'
        if(response.status===429)throw 'BUSY'
        throw 'UNAVAILABLE'
      }
      const session=response.headers.get('Mcp-Session-Id')
      if(method==='initialize'){
        if(!session||!/^[!-~]{1,256}$/.test(session))throw 'BAD_PROTOCOL'
        this.headers.set('Mcp-Session-Id',session)
        this.headers.set('MCP-Protocol-Version',version)
      }else if(session&&session!==this.headers.get('Mcp-Session-Id'))throw 'STALE'
      if(id===undefined)return {}
      const reply=await response.json()
      if(this!==current)throw 'CLOSED'
      if(reply?.jsonrpc!=='2.0'||reply.id!==id||reply.error||!reply.result)throw 'BAD_PROTOCOL'
      return reply.result
    }catch(error){
      if(controller.signal.aborted)throw controller.signal.reason
      throw typeof error==='string'?error:'UNAVAILABLE'
    }finally{
      clearTimeout(timeout)
      this.pending.delete(key)
    }
  }
  async tool(id:string,op:string,args:object){
    const result=await this.rpc('tools/call',{name:'triai_'+op,arguments:args},id)
    if(result.isError)return {id,error:result.content?.[0]?.text||'BAD_FRAME'}
    const value=result.structuredContent
    if(!value||value.workspace!==this.workspace||(this.release&&value.release!==this.release))throw 'STALE'
    return {id,result:value}
  }
  async connect(){
    const hello=await this.rpc('initialize',{protocolVersion:version,capabilities:{},
      clientInfo:{name:'triai-web',version:'0.1.0'}},'hello')
    if(hello.protocolVersion!==version||hello.serverInfo?.name!=='triai'||!hello.capabilities?.tools)throw 'BAD_PROTOCOL'
    await this.rpc('notifications/initialized',{})
    const probe=await this.tool('probe','context',{workspace:this.workspace})
    if(!probe.result)throw probe.error
    if(probe.result.rule_version!=='triai/1')throw 'BAD_PROTOCOL'
    if(typeof probe.result.release!=='string'||!probe.result.release.trim())throw 'NO_RELEASE'
    this.release=probe.result.release
    return {workspace:this.workspace,generation:this.generation,release:this.release}
  }
  close(){
    if(this===current)current=undefined
    for(const controller of this.pending.values())controller.abort('CANCELLED')
    if(this.headers.has('Mcp-Session-Id')){
      void fetch(this.endpoint,{method:'DELETE',headers:this.headers,credentials:'omit',
        redirect:'error',referrerPolicy:'no-referrer',keepalive:true}).catch(()=>{})
      this.headers.delete('Mcp-Session-Id')
    }
    this.headers.delete('Authorization')
  }
}

async function dispatch(op:string,p:Request){
  if(op==='connect'){
    if(current)throw 'BUSY'
    const peer=new Peer(p.attempt,p.workspace,p.endpoint,p.token)
    current=peer
    try{return await peer.connect()}catch(e){peer.close();throw e}
  }
  const peer=current
  if(op==='abort'){if(peer&&peer.attempt===p.attempt)peer.close();return}
  if(!peer||p.generation!==peer.generation)throw 'CLOSED'
  if(op==='disconnect'){peer.close();return}
  if(op==='status'){await peer.rpc('ping',{},crypto.randomUUID());return}
  if(op==='cancel'){
    if(peer.pending.has(p.id)){
      peer.pending.get(p.id)?.abort('CANCELLED')
      await peer.rpc('notifications/cancelled',{requestId:p.id})
    }
    return
  }
  if(op!=='send'||!allowed.has(p.frame.op)||p.frame.args.workspace!==peer.workspace)throw 'FORBIDDEN'
  const {id,op:tool,args}=p.frame
  if((tool!=='context'||args.release!==undefined)&&args.release!==peer.release)throw 'STALE'
  return peer.tool(id,tool,{...args,release:peer.release})
}

export async function command<T>(op:string,params:object):Promise<T>{
  return await dispatch(op,params as Request) as T
}

if(import.meta.hot)import.meta.hot.dispose(()=>current?.close())
