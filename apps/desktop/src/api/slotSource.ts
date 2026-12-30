import {useLayoutEffect,useState} from 'react'
import {available,sourceReply,type CallSource,type SourceFrame} from './callSource'
import {ServiceError,type Release} from './contracts'
import {protocol} from './generated'
import {nativeBridge,type NativeBridge} from './native'

type Subject=Release & {target:string;site:string;callee:string;honey_id:string}
type Bridge=NativeBridge & {callSource?:(subject:Subject)=>Promise<unknown>;positionSource?:unknown}
type Session={bridge:Bridge;generation:string;release:string;source:CallSource}
const retired=new WeakSet<Bridge>()
const valid=(s:unknown)=>typeof s==='string'&&!!s.trim()&&s.length<4096&&!/[\p{Cc}\p{Cs}]/u.test(s)
const utf8=new TextEncoder()

function decode(subject:Subject,reply:unknown){
  const keys=Object.keys(subject) as (keyof Subject)[]
  if(!reply||typeof reply!=='object'||Array.isArray(reply)||Reflect.ownKeys(reply).length!==8)
    throw new ServiceError('BAD_FRAME')
  const data:Record<string,unknown>={}
  for(const key of [...keys,'offset','chunk']){
    const field=Object.getOwnPropertyDescriptor(reply,key)
    if(!field?.enumerable||!Object.hasOwn(field,'value'))throw new ServiceError('BAD_FRAME')
    data[key]=field.value
  }
  if(keys.some(key=>data[key]!==subject[key]))throw new ServiceError('BAD_FRAME')
  // The private call has no envelope or repository selector. Reuse the same
  // byte-range and encoding checks as the managed repository reader.
  const {workspace,release,honey_id,target,site,callee}=subject
  const args={workspace,release,honey_id,repository:'root',args:[target,site,callee]}
  const frame:SourceFrame={id:honey_id,op:'call_source',args}
  const bytes=sourceReply(frame,{id:frame.id,result:{...args,offset:data.offset,chunk:data.chunk}})
  if(!Number.isSafeInteger(Number(bytes.offset)+utf8.encode(bytes.text).length))
    throw new ServiceError('BAD_FRAME')
  return bytes
}

export function useSlotSource({workspace,release}:Release,remote=false):CallSource|undefined{
  const bridge=remote?undefined:nativeBridge() as Bridge|undefined
  const generation=bridge?.generation
  const [session,setSession]=useState<Session>()
  useLayoutEffect(()=>{
    if(!bridge||retired.has(bridge)||bridge.protocol!==protocol||bridge.workspace!==workspace||
      !valid(workspace)||!valid(release)||!generation||!valid(generation)||bridge.positionSource!==undefined||
      typeof bridge.callSource!=='function'||typeof bridge.subscribe!=='function'||
      typeof bridge.subscribePositionReset!=='function')return
    const {callSource,subscribe,subscribePositionReset}=bridge
    const current=()=>nativeBridge()===bridge&&!retired.has(bridge)&&bridge.workspace===workspace&&
      bridge.protocol===protocol&&bridge.generation===generation&&bridge.callSource===callSource&&
      bridge.subscribe===subscribe&&bridge.subscribePositionReset===subscribePositionReset&&bridge.positionSource===undefined
    const denied=new Set<string>()
    let active=true,dirty=false,grant=new AbortController()
    const publish=()=>{
      const lifetime=grant.signal
      const source:CallSource={workspace,repository:'root',grant:lifetime,async read(binding,signal){
        function check(){
          if(!active||!current())throw new ServiceError('FORBIDDEN')
          if(signal.aborted)throw new ServiceError('CANCELLED')
          if(lifetime.aborted)throw new ServiceError('UNAVAILABLE')
        }
        check()
        if(!available(binding,workspace)||binding.release!==release||binding.args.some(n=>n.length>128)||
          !/^[a-f0-9]{64}$/.test(binding.honey_id))throw new ServiceError('BAD_FRAME')
        const [target,site,callee]=binding.args
        const subject={workspace,release,target,site,callee,honey_id:binding.honey_id}
        const key=JSON.stringify(subject)
        if(utf8.encode(key).length>=4096)throw new ServiceError('BAD_FRAME')
        if(denied.has(key))throw new ServiceError('FORBIDDEN')
        let stop!:()=>void
        const interrupted=new Promise<void>(resolve=>{stop=resolve})
        signal.addEventListener('abort',stop,{once:true})
        lifetime.addEventListener('abort',stop,{once:true})
        dirty=true
        try{
          const reply=await Promise.race([callSource.call(bridge,{...subject}),interrupted])
          check()
          return decode(subject,reply)
        }catch(error){
          check()
          const code=error instanceof Error?error.message:''
          if(code==='FORBIDDEN'||code==='UNAUTHORIZED'){
            denied.add(key)
            throw new ServiceError('FORBIDDEN')
          }
          if(code==='BAD_FRAME'||code==='BAD_SOURCE'||code==='BUSY')throw new ServiceError(code)
          throw new ServiceError('UNAVAILABLE')
        }finally{
          signal.removeEventListener('abort',stop)
          lifetime.removeEventListener('abort',stop)
        }
      }}
      setSession({bridge,generation,release,source})
    }
    const retire=()=>{
      if(!active)return
      retired.add(bridge)
      grant.abort()
    }
    const reset=()=>{
      if(!active||grant.signal.aborted)return
      if(!current()){retire();return}
      // Rotating the source invalidates the excerpt and reloads its summary.
      // Summary failures must never trigger a second rotation on their own.
      if(!dirty)return
      dirty=false
      grant.abort()
      grant=new AbortController()
      publish()
    }
    const stops:(()=>void)[]=[]
    window.addEventListener('pagehide',retire,{once:true})
    try{
      const stop=subscribe.call(bridge,event=>{if(event!=='connected'||!current())retire()})
      if(typeof stop!=='function')throw new ServiceError('FORBIDDEN')
      stops.push(stop)
      const unsubscribe=subscribePositionReset.call(bridge,reset)
      if(typeof unsubscribe!=='function')throw new ServiceError('FORBIDDEN')
      stops.push(unsubscribe)
      if(current()&&!grant.signal.aborted)publish()
    }catch{retire()}
    return ()=>{
      active=false
      grant.abort()
      window.removeEventListener('pagehide',retire)
      for(const stop of stops)try{stop()}catch{/* Host already closed. */}
    }
  },[bridge,generation,workspace,release])
  if(session&&session.bridge===bridge&&session.generation===generation&&session.release===release&&
    session.source.workspace===workspace)return session.source
}
