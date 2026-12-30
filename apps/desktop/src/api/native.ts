import {listenToAgents,activityOf} from './activity'
import { createService, ServiceError, type Frame } from './contracts'
import { protocol } from './generated'
import { decodeTrace } from './traceTimeline'
import { repositoryManagement, type Management } from './repositoryManagement'
import { windowAccess } from '../pages/settings/access'

// One capability per authenticated native window. The host owns the socket,
// authentication and grant. There is no command-name or file-path input.
export type NativeEvent = 'revoked' | 'disconnected' | 'connected'
export type NativeBridge = {
  readonly protocol:number
  readonly workspace:string
  readonly generation:string
  readonly remote?:true; readonly desktopStore?:true
  /** Resolves only after a pinned MCP handshake. The boolean describes the packaged Skill. */
  checkMcp?(release:string):Promise<boolean>
  revoke?():Promise<void>
  send(frame:Frame):Promise<unknown>
  cancel(requestId:string):Promise<void>
  subscribe(listener:(event:NativeEvent)=>void):()=>void
  /** Discard private excerpts when the transport is interrupted. */
  subscribePositionReset?(listener:()=>void):()=>void
}

export function nativeBridge():NativeBridge|undefined {
  return (window as Window & {triAI?:NativeBridge}).triAI
}

export function nativeSession(bridge:NativeBridge) {
  if (bridge.protocol!==protocol || typeof bridge.workspace!=='string' || !bridge.workspace.trim() ||
      typeof bridge.generation!=='string' || !bridge.generation.trim() ||
      typeof bridge.send!=='function' || typeof bridge.cancel!=='function' ||
      typeof bridge.subscribe!=='function') throw new ServiceError('BAD_PROTOCOL')
  const {workspace,generation}=bridge
  // A document reload may reuse the native peer while cancellation from the
  // previous WebView is still queued. Do not recycle its request numbers.
  const nonce=crypto.getRandomValues(new Uint32Array(3))
  let serial=nonce.reduce((n,word)=>(n<<32n)|BigInt(word),1n)<<64n
  const grant=new AbortController()
  let connection=new AbortController()
  let epoch=0
  let closed=false
  const listeners=new Set<()=>void>()
  const status=()=>grant.signal.aborted?'revoked':connection.signal.aborted?'disconnected':'connected'
  const service=createService({protocol,async send(frame,signal){
    if (grant.signal.aborted || frame.args.workspace!==workspace) return {id:frame.id,error:'FORBIDDEN'}
    if (connection.signal.aborted) throw new ServiceError('UNAVAILABLE')
    const transport=connection.signal
    const id=String(++serial)
    let cancelled=false
    let interrupt!:()=>void
    const aborted=new Promise<never>((_,reject)=>{
      interrupt=()=>reject(new ServiceError('CANCELLED'))
    })
    const cancel=()=>{
      if (cancelled) return
      cancelled=true
      interrupt()
      void Promise.resolve().then(()=>bridge.cancel(id)).catch(()=>{})
    }
    signal?.addEventListener('abort',cancel,{once:true})
    transport.addEventListener('abort',cancel,{once:true})
    try {
      const reply=await Promise.race([bridge.send({...frame,id}),aborted])
      if (grant.signal.aborted) return {id:frame.id,error:'FORBIDDEN'}
      if (transport.aborted) throw new ServiceError('UNAVAILABLE')
      if (!reply || typeof reply!=='object' || !('id' in reply) || reply.id!==id) return null
      if ('error' in reply && reply.error==='UNAUTHORIZED') {
        grant.abort()
        connection.abort()
      }
      if (frame.op==='trace') return {...decodeTrace(frame.args,reply),id:frame.id}
      return {...reply,id:frame.id}
    } finally {
      signal?.removeEventListener('abort',cancel)
      transport.removeEventListener('abort',cancel)
    }
  }})
  if(bridge.desktopStore)listenToAgents(service,grant.signal,()=>status()==='connected')
  const stop=bridge.subscribe(event=>{
    if (grant.signal.aborted) return
    if (event==='revoked'||bridge.workspace!==workspace||bridge.generation!==generation) {
      grant.abort()
      connection.abort()
    } else if (event==='disconnected') connection.abort()
    else if (event==='connected' && connection.signal.aborted) connection=new AbortController()
    else return
    activityOf(service)?.clear()
    epoch++
    listeners.forEach(fn=>fn())
  })
  let management:Management|undefined
  try {
    if(!bridge.remote) management=repositoryManagement(workspace,generation,grant.signal,()=>connection.signal,undefined,
      ()=>bridge.workspace===workspace&&bridge.generation===generation)
  } catch { /* Invalid optional capabilities cannot disable ordinary reads. */ }
  return {remote:bridge.remote,workspace,generation,management,service,status,epoch:()=>epoch,grant:grant.signal,
    settings:windowAccess(bridge,workspace,generation,grant.signal,status),
    subscribe(fn:()=>void){listeners.add(fn);return ()=>{listeners.delete(fn)}},
    close(){
      if (closed) return
      closed=true
      grant.abort()
      connection.abort()
      listeners.clear()
      stop()
    },
  }
}
