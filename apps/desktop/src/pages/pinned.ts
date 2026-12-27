import { useEffect, useState } from 'react'
import {ServiceError, type ErrorCode, type Release} from '../api/contracts'

export function same(scope:Release, reply:Release) {
  return scope.workspace===reply.workspace && scope.release===reply.release
}

// Every page has its own read lease. Hide the previous response even in the
// render preceding effect cleanup when a host, release or attempt changes.
export function usePinned<T extends Release>(
  scope:Release, read:(scope:Release,signal:AbortSignal)=>Promise<T>,
) {
  const {workspace,release} = scope
  const [attempt,bump] = useState(0)
  const [result,setResult] = useState<{value:T|false; key:string; source:typeof read; failure?:ErrorCode}>()
  const key = JSON.stringify([workspace,release,attempt])
  useEffect(()=>{
    const controller = new AbortController()
    async function load() {
      let value:T|false=false
      let failure:ErrorCode|undefined
      try {
        const reply = await read({workspace,release},controller.signal)
        if (same({workspace,release},reply)) value=reply
      } catch(error) { if(error instanceof ServiceError) failure=error.code }
      if (!controller.signal.aborted) setResult({value,key,source:read,failure})
    }
    void load()
    return ()=>controller.abort()
  },[workspace,release,read,key])
  return {data:result?.key===key && result.source===read ? result.value : undefined,
    failure:result?.key===key && result.source===read ? result.failure : undefined,
    reload:()=>bump(n=>n+1)}
}
