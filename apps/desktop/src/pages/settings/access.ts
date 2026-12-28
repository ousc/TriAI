import type {NativeBridge} from '../../api/native'

// Capture these capabilities once for the opened session. Never discover a
// replacement authority by looking up the current window after confirmation.
export function windowAccess(bridge:NativeBridge,workspace:string,generation:string,
  grant:AbortSignal,status:()=>string){
  const {revoke}=bridge
  const excerpts=bridge as NativeBridge & {
    positionSource?:unknown;callSource?:unknown;archiveSource?:unknown
  }
  const sources=[
    ...(typeof excerpts.positionSource==='function'?['代码位置']:[]),
    ...(typeof excerpts.callSource==='function'?['调用原文']:[]),
    ...(typeof excerpts.archiveSource==='function'?['归档片段']:[]),
  ]
  let busy=false
  return {
    sources,
    revoke:typeof revoke!=='function'?undefined:async(signal:AbortSignal)=>{
      if(busy||grant.aborted||signal.aborted||status()!=='connected'||
          bridge.workspace!==workspace||bridge.generation!==generation||bridge.revoke!==revoke)
        throw new Error('FORBIDDEN')
      busy=true
      try{
        await revoke.call(bridge)
        // A successful host revocation retires the shared grant, clearing
        // every open reader and cancelling its pending requests.
        if(!grant.aborted)throw new Error('UNAVAILABLE')
      }finally{busy=false}
    },
  }
}
