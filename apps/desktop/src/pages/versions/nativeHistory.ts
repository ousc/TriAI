import {ServiceError} from '../../api/contracts'
import type {Details} from './ReleasePicker'

const name=(v:unknown):v is string=>typeof v==='string'&&v!=='.'&&v!=='..'&&
  /^[\p{L}\p{N}_.-]+$/u.test(v)&&new TextEncoder().encode(v).length<=255
const oid=(v:unknown):v is string=>typeof v==='string'&&/^[0-9a-f]{40}(?:[0-9a-f]{24})?$/.test(v)

export function historyDetails(releases:string[],raw:unknown){
  const result=new Map<string,Details>()
  for(const id of releases)result.set(id,{unavailable:true})
  if(raw===undefined)return result
  if(!Array.isArray(raw)||!raw.length||raw.length>releases.length)throw new ServiceError('BAD_FRAME')
  const seen=new Set<string>()
  for(const record of raw){
    if(!Array.isArray(record)||record.length!==2)throw new ServiceError('BAD_FRAME')
    const [id,info]=record
    if(!result.has(id)||seen.has(id)||!Array.isArray(info)||info.length!==5)throw new ServiceError('BAD_FRAME')
    seen.add(id)
    const [repository,commit,overlay,profile,mounts]=info
    if(!name(repository)||!oid(commit)||typeof overlay!=='boolean'||typeof profile!=='string'||
      !/^[a-f0-9]{64}$/.test(profile)||!Array.isArray(mounts)||mounts.length>128)throw new ServiceError('BAD_FRAME')
    const slots=new Set<string>()
    const dependencies=mounts.map(row=>{
      if(!Array.isArray(row)||row.length!==4)throw new ServiceError('BAD_FRAME')
      const [slot,repo,revision,modified]=row
      if(!name(slot)||slots.has(slot)||!name(repo)||!oid(revision)||typeof modified!=='boolean')
        throw new ServiceError('BAD_FRAME')
      slots.add(slot)
      return slot+' · '+repo+' · '+revision+(modified?' · 含未提交变更':'')
    })
    result.set(id,{repository,commit,overlay,profile,dependencies})
  }
  return result
}

// Poll the authenticated active release without consuming a history cursor.
// Never change the reader's selection or advance an existing page on notice.
export function watchHead(grant:AbortSignal,read:(signal:AbortSignal)=>Promise<string>,
  notify:(head:string)=>void,missing?:()=>void){
  let stopped=false
  let active:AbortController|undefined
  let timer:ReturnType<typeof setTimeout>|undefined
  function stop(){
    stopped=true
    clearTimeout(timer)
    active?.abort()
    grant.removeEventListener('abort',stop)
    document.removeEventListener('visibilitychange',visibility)
    window.removeEventListener('focus',wake)
  }
  async function poll(){
    if(stopped||grant.aborted||active||document.hidden)return
    clearTimeout(timer)
    const request=new AbortController()
    active=request
    try{
      const head=await read(request.signal)
      if(!request.signal.aborted&&!grant.aborted&&!stopped)notify(head)
    }catch(error){
      if(request.signal.aborted||grant.aborted||stopped)return
      notify('')
      if(error instanceof ServiceError&&error.code==='NO_RELEASE')missing?.()
      if(error instanceof ServiceError&&['FORBIDDEN','UNAUTHORIZED','NO_RELEASE'].includes(error.code))stop()
    }finally{
      if(active===request){
        active=undefined
        if(!stopped&&!document.hidden)timer=setTimeout(poll,15000)
      }
    }
  }
  function wake(){void poll()}
  function visibility(){
    if(!document.hidden){wake();return}
    clearTimeout(timer)
    active?.abort()
    active=undefined
  }
  if(!grant.aborted){
    grant.addEventListener('abort',stop,{once:true})
    document.addEventListener('visibilitychange',visibility)
    window.addEventListener('focus',wake)
    if(!document.hidden)timer=setTimeout(poll,1500)
  }
  return stop
}
