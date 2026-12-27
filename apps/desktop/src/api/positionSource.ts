import {ServiceError,type Release} from './contracts'
import {protocol} from './generated'
import {nativeBridge,type NativeBridge} from './native'

type Subject={file:string;entity:string;honey_id:string}
type Request=Release&Subject
type Reader=(subject:Subject,signal:AbortSignal)=>Promise<{text:string;offset:string}>
type Bridge=NativeBridge&{positionSource?:(request:Request)=>Promise<unknown>}
const retired=new WeakSet<Bridge>()
const utf8=new TextEncoder()
const validId=(v:unknown)=>typeof v==='string'&&!!v.trim()&&!/[\p{Cc}\p{Cs}]/u.test(v)&&v.length<4096
const natural=(v:unknown)=>typeof v==='string'&&/^(0|[1-9][0-9]{0,127})$/.test(v)
const exact=(v:unknown,keys:string[]):v is Record<string,unknown>=>!!v&&typeof v==='object'&&
  !Array.isArray(v)&&Reflect.ownKeys(v).length===keys.length&&keys.every(k=>Object.hasOwn(v,k))

function decode(request:Request,reply:unknown){
  const keys=Object.keys(request) as (keyof Request)[]
  if(!exact(reply,[...keys,'offset','chunk'])||keys.some(key=>reply[key]!==request[key]))
    throw new ServiceError('BAD_FRAME')
  const {offset,chunk}=reply
  if(typeof offset!=='string'||offset.length>16||!natural(offset)||
    typeof chunk!=='string'||!chunk.length||chunk.length>4*Math.ceil(65536/3)||
    utf8.encode(JSON.stringify(reply)).length+1>98304)throw new ServiceError('BAD_FRAME')
  try{
    const raw=atob(chunk)
    if(!raw.length||raw.length>65536||btoa(raw)!==chunk||
      !Number.isSafeInteger(Number(offset)+raw.length))throw new ServiceError('BAD_FRAME')
    const bytes=Uint8Array.from(raw,c=>c.charCodeAt(0))
    const text=new TextDecoder('utf-8',{fatal:true,ignoreBOM:true}).decode(bytes)
    return {text,offset}
  }catch{throw new ServiceError('BAD_FRAME')}
}

export function positionSource({workspace,release}:Release):Reader|undefined{
  const bridge=nativeBridge() as Bridge|undefined
  if(!bridge||retired.has(bridge)||bridge.protocol!==protocol||bridge.workspace!==workspace||
    !validId(workspace)||!validId(release)||!validId(bridge.generation)||
    typeof bridge.positionSource!=='function'||typeof bridge.subscribe!=='function')return
  const {generation,positionSource:read,subscribe}=bridge
  const current=()=>!retired.has(bridge)&&nativeBridge()===bridge&&bridge.workspace===workspace&&
    bridge.generation===generation&&bridge.protocol===protocol&&bridge.positionSource===read&&bridge.subscribe===subscribe
  return async(subject,signal)=>{
    if(!current())throw new ServiceError('FORBIDDEN')
    if(signal.aborted)throw new ServiceError('CANCELLED')
    if(!exact(subject,['file','entity','honey_id']))throw new ServiceError('BAD_FRAME')
    const {file,entity,honey_id}=subject
    const request={workspace,release,file,entity,honey_id}
    if(!natural(file)||!natural(entity)||typeof honey_id!=='string'||!/^[a-f0-9]{64}$/.test(honey_id)||
      utf8.encode(JSON.stringify(request)).length+1>4096)throw new ServiceError('BAD_FRAME')

    let stop:(()=>void)|undefined
    let interrupt!:()=>void
    const interrupted=new Promise<void>(resolve=>{interrupt=resolve})
    let disconnected=false
    const retire=()=>{retired.add(bridge);interrupt()}
    function check(){
      if(!current())throw new ServiceError('FORBIDDEN')
      if(signal.aborted)throw new ServiceError('CANCELLED')
      if(disconnected)throw new ServiceError('UNAVAILABLE')
    }
    signal.addEventListener('abort',interrupt,{once:true})
    window.addEventListener('pagehide',retire,{once:true})
    try{
      stop=subscribe.call(bridge,event=>{
        if(event==='revoked')retire()
        if(event==='disconnected'){disconnected=true;interrupt()}
      })
      check()
      if(typeof stop!=='function')throw new ServiceError('FORBIDDEN')
      // The command has no cancellation parameter. Stop waiting locally and
      // discard subsequent bytes even if the native call never settles.
      const reply=await Promise.race([read.call(bridge,{...request}),interrupted])
      check()
      return decode(request,reply)
    }catch(error){
      check()
      const code=error instanceof Error?error.message:''
      if(code==='FORBIDDEN'||code==='UNAUTHORIZED')throw new ServiceError('FORBIDDEN')
      if(code==='BAD_SOURCE'||code==='BAD_FRAME'||code==='BUSY')throw new ServiceError(code)
      throw new ServiceError('UNAVAILABLE')
    }finally{
      signal.removeEventListener('abort',interrupt)
      window.removeEventListener('pagehide',retire)
      if(typeof stop==='function')try{stop()}catch{/* no bridge diagnostics */}
    }
  }
}
