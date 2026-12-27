import { useEffect, useMemo, useSyncExternalStore } from 'react'
import { createRequests, type PageLoader } from '../api/requests'
import { describe } from '../ui/feedback/Feedback'

// The key includes release and every input affecting the query. A different
// key constructs a new reader before render and cancels the prior read on exit.
export function useWindow<T>(key:readonly string[],load:PageLoader<T>,id:(item:T)=>string) {
  const name = JSON.stringify(key)
  const requests = useMemo(()=>createRequests(name,load,id),[name])
  const state = useSyncExternalStore(requests.subscribe,requests.snapshot)
  useEffect(()=>{
    void requests.more()
    return requests.cancel
  },[requests])
  const feedback = state.failure && describe(state.failure)
  return {...state,busy:state.requestId==='0'||state.busy,error:feedback?.text,
    action:feedback?.action,more:requests.more,cancel:requests.cancel}
}
