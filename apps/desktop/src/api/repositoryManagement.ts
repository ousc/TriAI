import {ServiceError} from './contracts'
import {createBindingHost,type BindingFrame} from '../pages/repositories/bindingHost'
import {protocol} from './generated'
import {createSyncHost,validId,type SyncFrame,type SyncHost} from '../pages/repositories/sync'
import {localReply} from './local'
import {available,sourceReply,type SourceFrame,type CallSource} from './callSource'
import {directoryFrame,directoryReply,directorySession,type DirectoryFrame,type DirectoryHost} from './directory'
import {publicationReaders,type PublicationFrame,type PublicationRead,type ReviewPort} from './publication'
import type {ReadOverview} from '../pages/overview/Overview'
import type {HistoryHost} from '../pages/versions/ReleasePicker'
import type {LocalInput,LocalOutput} from './local.generated'
export type {PublicationFrame} from './publication'

type JobOp='jobs'|'job_events'|'job_cancel'|'job_retry'
type JobArgs<K extends JobOp>=LocalInput[K]&{repository:string}
export type JobFrame<K extends JobOp=JobOp>={id:string;op:K;args:JobArgs<K>}
export type JobPort=<K extends JobOp>(op:K,args:JobArgs<K>,signal:AbortSignal)=>Promise<LocalOutput[K]>

// A distinct, optional capability. The list is issued by the authorized native
// host, never populated using route IDs, R01 facts or a client-side directory.
export interface RepositoryBridge {
  readonly protocol:number
  readonly workspace:string
  readonly generation:string
  readonly repositories:readonly string[]
  send(frame:SyncFrame):Promise<unknown>
  task?(frame:JobFrame):Promise<unknown>
  source?(frame:SourceFrame):Promise<unknown>
  directory?(frame:DirectoryFrame):Promise<unknown>
  publication?(frame:PublicationFrame):Promise<unknown>
  bindings?(frame:BindingFrame):Promise<unknown>
  subscribe(listener:(event:'revoked')=>void):()=>void
}
export type Management=SyncHost & {
  readonly bindings?:import('../pages/repositories/BindingEditor').BindingHost
  readonly search?:import('../pages/search/nativeSearch').SearchRead
  readonly workspace:string
  readonly repositories:readonly string[]
  readonly grant:AbortSignal
  readonly task?:JobPort
  readonly source?:CallSource
  readonly directory?:DirectoryHost
  readonly overview?:ReadOverview
  readonly history?:HistoryHost
  readonly symbol?:PublicationRead<'symbol'>
  readonly compare?:PublicationRead<'compare'>
  readonly reviewQueue?:ReviewPort<'review_queue'>
  readonly reviewDecide?:ReviewPort<'review_decide'>
  close():void
}

export function repositoryManagement(
  workspace:string,generation:string,readGrant:AbortSignal,connection:()=>AbortSignal,
  bridge=(window as Window & {triAIRepositories?:RepositoryBridge}).triAIRepositories,
  readerIsCurrent=()=>true,
):Management|undefined {
  if(!bridge || !validId(workspace) || readGrant.aborted ||
    bridge.protocol!==protocol||bridge.workspace!==workspace||bridge.generation!==generation||
    !Array.isArray(bridge.repositories)||!bridge.repositories.length||!bridge.repositories.every(validId)||
    new Set(bridge.repositories).size!==bridge.repositories.length||
    typeof bridge.subscribe!=='function'||typeof bridge.send!=='function') return
  const repositories=Object.freeze([...bridge.repositories])
  const grant=new AbortController()
  const directoryGrant=new AbortController()
  const versions=new Map<string,string>()
  const verified=new Map<string,AbortSignal>()
  const requests=new Map<string,symbol>()
  let stop:(()=>void)|undefined
  function close(){
    if(grant.signal.aborted) return
    versions.clear()
    verified.clear()
    requests.clear()
    readGrant.removeEventListener('abort',close)
    directoryGrant.abort()
    grant.abort()
    try {stop?.()} catch { /* A retired capability remains retired. */ }
  }
  try {
    stop=bridge.subscribe(close)
    if(grant.signal.aborted||typeof stop!=='function'){
      if(typeof stop==='function') stop()
      return
    }
  } catch {return}
  readGrant.addEventListener('abort',close,{once:true})
  function checkWorkspace() {
    if (grant.signal.aborted||readGrant.aborted||!readerIsCurrent()||bridge!.workspace!==workspace||bridge!.generation!==generation||
        !Array.isArray(bridge!.repositories)||bridge!.repositories.length!==repositories.length||
        repositories.some((id,index)=>bridge!.repositories[index]!==id)) {
      close()
      throw new ServiceError('FORBIDDEN')
    }
  }
  function check(repository:string) {
    checkWorkspace()
    if(!repositories.includes(repository)) throw new ServiceError('FORBIDDEN')
  }
  const nonce=crypto.getRandomValues(new Uint32Array(3)).reduce((n,word)=>(n<<32n)|BigInt(word),1n)<<64n
  async function dispatch(signal:AbortSignal,send:()=>Promise<unknown>,capability=grant.signal){
    const socket=connection()
    if(capability.aborted)throw new ServiceError('FORBIDDEN')
    if(socket.aborted) throw new ServiceError('UNAVAILABLE')
    let interrupt!:()=>void
    const ended=new Promise<never>((_,reject)=>{
      interrupt=()=>reject(new ServiceError(capability.aborted?'FORBIDDEN':signal.aborted?'CANCELLED':'UNAVAILABLE'))
    })
    const signals=[socket,capability,signal]
    for(const item of signals) item.addEventListener('abort',interrupt,{once:true})
    try {
      // Cancelling this view discards delivery only. Only an explicit
      // repository cancellation or job_cancel can stop a running job.
      return await Promise.race([send(),ended])
    } finally {
      for(const item of signals) item.removeEventListener('abort',interrupt)
    }
  }
  const host=createSyncHost(workspace,(frame,signal)=>dispatch(signal,()=>bridge.send(frame)),nonce)
  let next=nonce
  const publication=bridge.publication
  const edit=bridge.bindings
  const bindings=typeof edit==='function' && repositories.length===1
    ? createBindingHost(workspace,repositories[0],connection,()=>{
        checkWorkspace()
        if (bridge.bindings!==edit || bridge.protocol!==protocol) {
          close()
          throw new ServiceError('FORBIDDEN')
        }
      },close,(frame,signal)=>dispatch(signal,()=>edit.call(bridge,frame)))
    : undefined
  function checkPublication(){
    checkWorkspace()
    if(bridge!.publication!==publication||bridge!.protocol!==protocol){
      close()
      throw new ServiceError('FORBIDDEN')
    }
  }
  const readers=typeof publication==='function'?publicationReaders(
    workspace,grant.signal,connection,checkPublication,close,()=> 'publication-'+String(++next),
    (frame,signal)=>dispatch(signal,()=>publication.call(bridge,frame)),
  ):undefined
  // Legacy directory-only windows hold one fixed snapshot. New windows can
  // select a publication, still within one explicitly bound repository.
  const directoryMethod=bridge.directory
  const beginListing=readers&&typeof directoryMethod==='function'&&repositories.length===1?
    directorySession(directoryGrant.signal):undefined
  let tree:{release:string;commit:string}|undefined
  const directory:DirectoryHost|undefined=typeof directoryMethod!=='function'||repositories.length!==1?undefined:{
    workspace,repository:repositories[0],grant:directoryGrant.signal,
    async list(release,path,cursor,signal){
      const repository=repositories[0]
      const validate=()=>{
        check(repository)
        if(directoryGrant.signal.aborted||bridge.directory!==directoryMethod||
          (beginListing&&(bridge.publication!==publication||bridge.protocol!==protocol)))throw new ServiceError('FORBIDDEN')
        if(signal.aborted)throw new ServiceError('CANCELLED')
        if(tree&&tree.release!==release)throw new ServiceError('NO_RELEASE')
      }
      let listing:ReturnType<NonNullable<typeof beginListing>>|undefined
      try{
        validate()
        const socket=connection()
        const frame=directoryFrame('directory-'+String(++next),{workspace,repository,release,path,cursor})
        listing=beginListing?.(frame,socket)
        const reply=await dispatch(signal,()=>directoryMethod.call(bridge,structuredClone(frame)),directoryGrant.signal)
        validate()
        if(socket.aborted||socket!==connection())throw new ServiceError('UNAVAILABLE')
        const page=directoryReply(frame,reply)
        if(listing)listing.accept(page)
        else{
          if(tree&&tree.commit!==page.commit)throw new ServiceError('BAD_FRAME')
          tree={release,commit:page.commit}
        }
        return page
      }catch(error){
        if(directoryGrant.signal.aborted||error instanceof ServiceError&&
            (error.code==='FORBIDDEN'||error.code==='UNAUTHORIZED')){
          directoryGrant.abort()
          throw new ServiceError('FORBIDDEN')
        }
        listing?.check()
        throw error instanceof ServiceError?error:new ServiceError('UNAVAILABLE')
      }finally{listing?.done()}
    },
  }
  // R18 has no repository field. Only the native single-repository grant
  // can supply it; do not infer one from navigation or a repository picker.
  const sourceMethod=bridge.source
  const source:CallSource|undefined=typeof sourceMethod!=='function'||repositories.length!==1?undefined:{
    workspace,repository:repositories[0],grant:grant.signal,
    async read(binding,signal){
      const repository=repositories[0]
      check(repository)
      if(!available(binding,workspace)||bridge.source!==sourceMethod)throw new ServiceError('FORBIDDEN')
      if(signal.aborted)throw new ServiceError('CANCELLED')
      const socket=connection()
      const frame:SourceFrame={id:'source-'+String(++next),op:'call_source',args:{
        workspace,repository,release:binding.release,honey_id:binding.honey_id,args:[...binding.args],
      }}
      let reply:unknown
      try{
        reply=await dispatch(signal,()=>sourceMethod.call(bridge,structuredClone(frame)))
        check(repository)
        if(signal.aborted)throw new ServiceError('CANCELLED')
        if(socket.aborted||socket!==connection()||bridge.source!==sourceMethod)throw new ServiceError('UNAVAILABLE')
      }catch(error){
        // A rejected invocation has no correlated witness. It cannot scope a denial.
        const code=error instanceof ServiceError?error.code:error instanceof Error?error.message:error
        if(code==='FORBIDDEN'||code==='UNAUTHORIZED'||code==='NO_RELEASE'||code==='BAD_FRAME'){
          close()
          throw new ServiceError('FORBIDDEN')
        }
        throw error instanceof ServiceError?error:new ServiceError('UNAVAILABLE')
      }
      try{return sourceReply(frame,reply)}
      catch(error){
        if(error instanceof ServiceError&&error.code==='FORBIDDEN'||
           error instanceof ServiceError&&error.code==='BAD_FRAME'&&
           (!reply||typeof reply!=='object'||Object.hasOwn(reply,'error')||!Object.hasOwn(reply,'result')))close()
        throw error
      }
    },
  }
  const task:JobPort|undefined=typeof bridge.task!=='function'?undefined:async <K extends JobOp>(
    op:K,args:JobArgs<K>,signal:AbortSignal,
  ):Promise<LocalOutput[K]>=>{
    const {repository}=args
    check(repository)
    if(args.workspace!==workspace) throw new ServiceError('FORBIDDEN')
    if(signal.aborted) throw new ServiceError('CANCELLED')
    const socket=connection()
    const frame:JobFrame<K>={id:'task-'+String(++next),op,args:structuredClone(args)}
    try {
      const reply=await dispatch(signal,()=>bridge.task!(frame))
      check(repository)
      if(signal.aborted) throw new ServiceError('CANCELLED')
      if(socket.aborted||socket!==connection()) throw new ServiceError('UNAVAILABLE')
      return localReply<K>(frame,reply)
    } catch(error) {
      if(grant.signal.aborted||error instanceof ServiceError&&(error.code==='UNAUTHORIZED'||error.code==='FORBIDDEN')){
        close()
        throw new ServiceError('FORBIDDEN')
      }
      throw error instanceof ServiceError?error:new ServiceError('UNAVAILABLE')
    }
  }
  return {workspace,repositories,grant:grant.signal,close,task,source,directory,bindings,...readers,async request(args,signal){
    const {repository}=args
    check(repository)
    if(args.workspace!==workspace) throw new ServiceError('FORBIDDEN')
    if(signal.aborted) throw new ServiceError('CANCELLED')
    const socket=connection()
    if(args.action!=='status'&&(versions.get(repository)!==args.revision||verified.get(repository)!==socket))
      throw new ServiceError('STALE_PARENT')
    verified.delete(repository)
    const ticket=Symbol()
    requests.set(repository,ticket)
    try {
      const result=await host.request(args,signal)
      check(repository)
      if(socket.aborted||socket!==connection()) throw new ServiceError('UNAVAILABLE')
      if(signal.aborted||requests.get(repository)!==ticket) throw new ServiceError('CANCELLED')
      const prior=versions.get(repository)
      if(prior!==undefined&&BigInt(result.revision)<BigInt(prior)) throw new ServiceError('STALE_PARENT')
      versions.set(repository,result.revision)
      verified.set(repository,socket)
      return result
    } catch(error) {
      if(grant.signal.aborted||error instanceof ServiceError&&(error.code==='UNAUTHORIZED'||error.code==='FORBIDDEN')){
        close()
        throw new ServiceError('FORBIDDEN')
      }
      throw error instanceof ServiceError?error:new ServiceError('UNAVAILABLE')
    } finally {
      if(requests.get(repository)===ticket) requests.delete(repository)
    }
  }}
}
