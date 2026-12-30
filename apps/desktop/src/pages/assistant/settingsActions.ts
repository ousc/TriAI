import type {Session} from '../pulls/client'
import {checkStatus,type SyncStatus} from '../repositories/sync'

const fields=['large','reduceMotion','hideActivity'] as const
const storageKey='triai.reading.1'
function invalid():never {throw Error('BAD_FRAME')}
function exact(args:Record<string,unknown>,allowed:readonly string[]){
  if(Object.keys(args).some(key=>!allowed.includes(key)))invalid()
}
function number(value:unknown,min:number,max:number){
  if(typeof value!=='number'||!Number.isSafeInteger(value)||value<min||value>max)return invalid()
  return value
}
function preferences(write:boolean,args:Record<string,unknown>){
  exact(args,write?fields:[])
  if(write&&!Object.keys(args).length)invalid()
  let raw:unknown
  try{raw=JSON.parse(localStorage.getItem(storageKey)??'{}')}catch{throw Error('UNAVAILABLE')}
  if(!raw||typeof raw!=='object'||Array.isArray(raw))return invalid()
  const result={large:false,reduceMotion:false,hideActivity:false}
  for(const key of fields){
    const stored=(raw as Record<string,unknown>)[key]
    if(Object.hasOwn(args,key)&&typeof args[key]!=='boolean')invalid()
    result[key]=Object.hasOwn(args,key)?args[key]===true:stored===true
  }
  if(write){
    const encoded=JSON.stringify(result)
    localStorage.setItem(storageKey,encoded)
    if(localStorage.getItem(storageKey)!==encoded)throw Error('UNAVAILABLE')
    window.dispatchEvent(new Event('triai:reading'))
  }
  return result
}
function summary(s:SyncStatus){
  const {repository,revision,enabled,paused,interval_seconds,running,next_sync,last_success,failure}=s
  return {repository,revision,enabled,paused,interval_seconds,running,next_sync,last_success,failure}
}

// The caller obtains confirmation for writes. Only display preferences and the
// granted repository scheduler are exposed, never arbitrary settings or storage.
export async function runSettings(action:string,args:Record<string,unknown>,session:Session|undefined,signal:AbortSignal){
  signal.throwIfAborted()
  if(!args||typeof args!=='object'||Array.isArray(args))return invalid()
  args={...args}
  if(action==='settings.get'||action==='settings.update')return preferences(action==='settings.update',args)
  if(!['schedule.list','schedule.update','schedule.remove'].includes(action))return invalid()
  const host=session?.management
  if(!session||!host||host.workspace!==session.workspace)throw Error('FORBIDDEN')
  const {workspace,repositories}=host
  function check(){
    signal.throwIfAborted()
    if(session?.grant.aborted||host?.grant.aborted)throw Error('FORBIDDEN')
  }
  check()
  const id=args.repository
  if(action!=='schedule.list'||Object.hasOwn(args,'repository')){
    if(typeof id!=='string'||!repositories.includes(id))throw Error('FORBIDDEN')
  }
  const status=async(repository:string)=>{
    check()
    const scope={workspace,repository}
    const response=await host.request({...scope,action:'status'},signal)
    check()
    return checkStatus(scope,response)
  }
  if(action==='schedule.list'){
    exact(args,['repository','offset','limit'])
    const offset=args.offset===undefined?0:number(args.offset,0,Number.MAX_SAFE_INTEGER)
    const limit=args.limit===undefined?10:number(args.limit,1,50)
    const targets=typeof id==='string'?[id]:repositories
    const page=targets.slice(offset,offset+limit)
    const items:ReturnType<typeof summary>[]=[]
    for(const repository of page)items.push(summary(await status(repository)))
    return {items,total:targets.length,next_offset:offset+items.length<targets.length?offset+items.length:null}
  }
  if(typeof id!=='string')return invalid()
  const remove=action==='schedule.remove'
  exact(args,remove?['repository','revision']:['repository','revision','enabled','paused','interval_seconds'])
  const {enabled,paused,interval_seconds,revision}=args
  if(!remove&&enabled===undefined&&paused===undefined&&interval_seconds===undefined)return invalid()
  if(enabled!==undefined&&typeof enabled!=='boolean')return invalid()
  if(paused!==undefined&&typeof paused!=='boolean')return invalid()
  const seconds=interval_seconds===undefined?undefined:number(interval_seconds,1,31536000)
  const current=await status(id)
  if(revision!==undefined&&revision!==current.revision)throw Error('STALE_PARENT')
  const policy={
    enabled:remove?false:enabled??(seconds!==undefined||current.enabled),
    paused:remove?false:paused??current.paused,
    interval_seconds:seconds??current.interval_seconds,
  }
  if(policy.enabled===current.enabled&&policy.paused===current.paused&&policy.interval_seconds===current.interval_seconds)
    return summary(current)
  check()
  const scope={workspace,repository:id}
  const result=await host.request({...scope,action:'configure',revision:current.revision,...policy},signal)
  check()
  const saved=checkStatus(scope,result,current)
  window.dispatchEvent(new Event('triai:index-activity'))
  return summary(saved)
}
