import { ServiceError, type ErrorCode } from './contracts'

type Page<T> = {items:readonly T[]; next_cursor:string|null; coverage:'complete'|'partial'|'unknown'}
type Window<T> = {
  requestId:string; rows:T[]; cursor?:string|null; busy:boolean; failure?:ErrorCode; partial:boolean; unknown?:boolean
}
export type PageLoader<T> = (cursor:string|undefined,signal:AbortSignal,requestId:string)=>Promise<Page<T>>

// Each reader owns exactly one immutable, pinned query. Logical IDs distinguish
// late attempts. The transport owns its separate wire IDs and cancellation.
export function createRequests<T>(queryKey:string, load:PageLoader<T>, identity:(item:T)=>string) {
  let current:Window<T> = {rows:[],busy:false,requestId:'0',partial:false}
  let active:AbortController|undefined
  const cursors = new Set<string>()
  const observers = new Set<()=>void>()
  let sequence = 0n
  function publish(next:Window<T>) {
    current = next
    observers.forEach(listener=>listener())
  }
  function cancel() {
    const previous = active
    active = undefined
    previous?.abort()
    if (current.busy) publish({...current,busy:false,failure:'CANCELLED'})
  }
  async function more() {
    const failure = current.failure
    if (active || current.cursor === null || failure === 'FORBIDDEN' || failure === 'UNAUTHORIZED') return
    if (failure === 'BAD_CURSOR') {
      cursors.clear()
      current = {rows:[],busy:false,requestId:current.requestId,partial:false}
    }
    const request = new AbortController()
    active = request
    const requestId = String(++sequence)
    publish({...current,busy:true,failure:undefined,requestId})
    try {
      const page = await load(current.cursor ?? undefined,request.signal,requestId)
      if (active !== request || request.signal.aborted) return
      const next = page.next_cursor
      if (next !== null && (!next || cursors.has(next))) throw new ServiceError('BAD_CURSOR')
      const rows = new Map(current.rows.map(row=>[identity(row),row] as const))
      for (const row of page.items) rows.set(identity(row),row)
      if (next !== null) cursors.add(next)
      active = undefined
      publish({requestId,busy:false,rows:[...rows.values()],cursor:next,
        partial:current.partial || page.coverage!=='complete',unknown:current.unknown || page.coverage==='unknown'})
    } catch (error) {
      if (active !== request || request.signal.aborted) return
      const code = error instanceof ServiceError ? error.code : 'UNAVAILABLE'
      active = undefined
      if (code === 'FORBIDDEN' || code === 'UNAUTHORIZED') {
        cursors.clear()
        publish({requestId,rows:[],busy:false,partial:true,failure:code})
      } else publish({...current,busy:false,failure:code})
    }
  }
  return {
    queryKey, more, cancel,
    snapshot:()=>current,
    subscribe(listener:()=>void) {
      observers.add(listener)
      return ()=>{observers.delete(listener)}
    },
  }
}
