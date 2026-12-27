import { ServiceError, type Release } from '../api/contracts'

export type Activity = Release & {
  sequence:string
  // The optional generation is independent of event order. A completed older
  // build can have a later event sequence than the current build.
  generation?:string
  target:string
  tasks:readonly {id:string}[]
}
type Source<T> = {
  subscribe(scope:Release,emit:(snapshot:T)=>void,lost:()=>void,signal:AbortSignal):void
  // Reconnects without read() must send a full snapshot first, never deltas.
  read?(scope:Release,signal:AbortSignal):Promise<T>
}
const natural = /^(0|[1-9][0-9]*)$/

export function activityStream<T extends Activity>(scope:Release, source:Source<T>,
  publish:(snapshot:T)=>void, disconnected:()=>void, denied?:()=>void) {
  let current:AbortController|undefined
  let previous:T|undefined
  function close() {
    const old = current
    current = undefined
    old?.abort()
  }
  function connect() {
    if (current) return
    const controller=new AbortController()
    current=controller
    const signal=controller.signal
    function lost(reason?:unknown) {
      if (signal.aborted) return
      close()
      if (denied && reason instanceof ServiceError && (reason.code==='FORBIDDEN'||reason.code==='UNAUTHORIZED')) {
        previous=undefined
        denied()
        return
      }
      disconnected()
    }
    let confirmed=false
    function accept(snapshot:T,authoritative=false) {
      if (signal.aborted) return
      if (snapshot.workspace!==scope.workspace || snapshot.release!==scope.release ||
          !natural.test(snapshot.sequence) || (snapshot.generation!==undefined && !natural.test(snapshot.generation))) {
        if(authoritative) lost()
        return
      }
      if (previous) {
        if (BigInt(snapshot.sequence)<BigInt(previous.sequence)) {
          if (authoritative && !confirmed) lost()
          return
        }
        if (snapshot.sequence===previous.sequence) {
          if (confirmed) return
          if (snapshot.generation!==previous.generation || snapshot.target!==previous.target) return lost()
        }
        if (previous.generation!==undefined) {
          if (snapshot.generation===undefined || BigInt(snapshot.generation)<BigInt(previous.generation)) {
            if(authoritative && !confirmed) lost()
            return
          }
          if (snapshot.generation===previous.generation && snapshot.target!==previous.target) {lost();return}
        }
      }
      if (new Set(snapshot.tasks.map(t=>t.id)).size!==snapshot.tasks.length) {lost();return}
      confirmed=true
      previous=snapshot
      publish(snapshot)
    }
    try {
      // Subscribe first so updates between handshake and snapshot cannot be lost.
      source.subscribe(scope,s=>accept(s),lost,signal)
      if (source.read && !signal.aborted) void source.read(scope,signal).then(s=>accept(s,true)).catch(lost)
    } catch(error) {lost(error)}
  }
  return {connect,close}
}
