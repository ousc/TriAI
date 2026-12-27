import { useSyncExternalStore } from 'react'

// Check the live signal at render time, including when already revoked before
// the listener was attached. Unsubscribe on grant replacement or unmount.
export function useRevoked(grant?:AbortSignal) {
  return useSyncExternalStore(notify=>{
    grant?.addEventListener('abort',notify)
    return ()=>grant?.removeEventListener('abort',notify)
  },()=>grant?.aborted===true)
}
