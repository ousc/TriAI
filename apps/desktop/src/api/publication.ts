import {ServiceError} from './contracts'
import {localReply,type LocalFrame} from './local'
import type {LocalInput,LocalOutput} from './local.generated'
import type {ReadOverview,Summary} from '../pages/overview/Overview'
import type {HistoryHost} from '../pages/versions/ReleasePicker'

export type PublicationFrame=LocalFrame<'overview'>|LocalFrame<'history'>|LocalFrame<'symbol'>|LocalFrame<'compare'>
  |LocalFrame<'review_queue'>|LocalFrame<'review_decide'>
export type PublicationRead<K extends 'symbol'|'compare'>=(args:LocalInput[K],signal:AbortSignal)=>Promise<LocalOutput[K]>
export type ReviewPort<K extends 'review_queue'|'review_decide'>=(args:LocalInput[K],signal:AbortSignal)=>Promise<LocalOutput[K]>
type Send=(frame:PublicationFrame,signal:AbortSignal)=>Promise<unknown>
type Readers={
  overview:ReadOverview;history:HistoryHost;symbol:PublicationRead<'symbol'>;compare:PublicationRead<'compare'>
  reviewQueue:ReviewPort<'review_queue'>;reviewDecide:ReviewPort<'review_decide'>
}
type Chain={socket:AbortSignal;pool:'history'|'compare'|'review_queue';scope:string;seen:Set<string>;tokens:Set<string>}
type ReviewView={chain:Chain;revision?:string;writable:Set<string>}
const natural=(value:unknown):value is string=>typeof value==='string'&&/^(0|[1-9][0-9]*)$/.test(value)
const decimal=(value:unknown):value is string=>typeof value==='string'&&
  /^(0|[1-9][0-9]{0,19})$/.test(value)&&BigInt(value)<=18446744073709551615n
const identifier=(value:unknown):value is string=>typeof value==='string'&&
  !!value.trim()&&!/[\p{Cc}\p{Cs}\ufffd]/u.test(value)
const token=(value:unknown):value is string=>typeof value==='string'&&/^[0-9a-f]{64}$/.test(value)
function exact(value:unknown,fields:string[]):value is Record<string,unknown>{
  return !!value&&typeof value==='object'&&!Array.isArray(value)&&
    Object.keys(value).length===fields.length&&fields.every(key=>Object.hasOwn(value,key))
}

function projection(raw:string,fields:string[]){
  if(typeof raw!=='string')throw new ServiceError('BAD_FRAME')
  let s:unknown
  try{s=JSON.parse(raw)}catch{throw new ServiceError('BAD_FRAME')}
  // These projections are flat. Count separators outside strings as well as
  // decoded keys so JSON.parse cannot silently overwrite a duplicate.
  if(!exact(s,fields)||raw.replace(/"(?:[^"\\]|\\.)*"/gu,'').split(':').length!==fields.length+1)
    throw new ServiceError('BAD_FRAME')
  return s
}

export function symbolLocation(raw:string):{file:string;start:string;end:string}{
  const {file,start,end}=projection(raw,['file','start','end'])
  // Compare canonical decimal strings without narrowing arbitrary Nat values.
  if(!natural(file)||!natural(start)||!natural(end)||start.length>end.length||
    (start.length===end.length&&start>end))throw new ServiceError('BAD_FRAME')
  return {file,start,end}
}

export type ReviewCandidate={
  proposal:string;revision:string;fragment:string;claim:string;item:string;task:string
  status:'pending'|'confirmed'|'rejected'|'conflict';writable:boolean
}
export function reviewCandidate(raw:string):ReviewCandidate{
  const row=projection(raw,['proposal','revision','fragment','claim','item','task','status','writable'])
  const {proposal,revision,fragment,claim,item,task,status,writable}=row
  if(!token(proposal)||!identifier(revision)||!identifier(fragment)||!identifier(claim)||
    !identifier(item)||!identifier(task)||typeof writable!=='boolean'||(writable&&status!=='pending')||
    (status!=='pending'&&status!=='confirmed'&&status!=='rejected'&&status!=='conflict'))
    throw new ServiceError('BAD_FRAME')
  return {proposal,revision,fragment,claim,item,task,status,writable}
}

function summary(raw:string):NonNullable<Summary['publication']>{
  const s=projection(raw,['active_release','published_generation','target_generation','pending','rule_version',
    'repositories','coverage','failures','candidates','index_ready'])
  if(!identifier(s.active_release)||!decimal(s.published_generation)||
    !(s.target_generation===null||decimal(s.target_generation))||
    (s.target_generation!==null&&BigInt(s.target_generation)<BigInt(s.published_generation))||
    typeof s.pending!=='boolean'||s.pending!==(s.target_generation!==null&&s.target_generation!==s.published_generation)||
    s.rule_version!=='triai/1'||!decimal(s.repositories)||!decimal(s.failures)||!decimal(s.candidates)||
    !(s.coverage==='unknown'||s.coverage==='partial'||s.coverage==='complete')||
    typeof s.index_ready!=='boolean')throw new ServiceError('BAD_FRAME')
  return {active_release:s.active_release,published_generation:s.published_generation,
    target_generation:s.target_generation,pending:s.pending,rule_version:s.rule_version,
    repositories:s.repositories,coverage:s.coverage,failures:s.failures,candidates:s.candidates,
    index_ready:s.index_ready}
}

export function publicationReaders(workspace:string,grant:AbortSignal,connection:()=>AbortSignal,
  validate:()=>void,close:()=>void,id:()=>string,send:Send):Readers{
  const chains=new Map<string,Chain>()
  const views=new Map<string,ReviewView>()
  const deciding=new Set<string>()
  grant.addEventListener('abort',()=>{chains.clear();views.clear();deciding.clear()},{once:true})
  function begin(socket:AbortSignal,pool:Chain['pool'],scope:string,args:{cursor?:string}):{chain:Chain;cursor?:string}{
    if(!Object.hasOwn(args,'cursor'))return {chain:{socket,pool,scope,seen:new Set(),tokens:new Set()}}
    const {cursor}=args
    if(!token(cursor))throw new ServiceError('BAD_CURSOR')
    const chain=chains.get(cursor)
    if(!chain||chain.socket!==socket||chain.pool!==pool||chain.scope!==scope)throw new ServiceError('BAD_CURSOR')
    // A cursor is single-use even if cancellation races with delivery.
    chains.delete(cursor)
    return {chain,cursor}
  }
  function finish(chain:Chain,rows:string[],next:string|null){
    if(rows.length>10||new Set(rows).size!==rows.length||
      rows.some(r=>!identifier(r)||chain.seen.has(r))||
      next!==null&&(!token(next)||chain.tokens.has(next)||chains.has(next)||rows.length!==10))
      throw new ServiceError('BAD_FRAME')
    if(next!==null){
      for(const row of rows)chain.seen.add(row)
      chain.tokens.add(next)
      const pool=[...chains].filter(([,entry])=>entry.pool===chain.pool)
      if(pool.length>=8)chains.delete(pool[0][0])
      chains.set(next,chain)
    }
  }
  function check(signal:AbortSignal,socket:AbortSignal){
    validate()
    if(signal.aborted)throw new ServiceError('CANCELLED')
    if(socket.aborted||socket!==connection())throw new ServiceError('UNAVAILABLE')
  }
  async function receive(frame:PublicationFrame,signal:AbortSignal,socket:AbortSignal){
    let scopedDenial=false
    try{
      const reply=await send(structuredClone(frame),signal)
      check(signal,socket)
      if(!reply||typeof reply!=='object'||!Object.hasOwn(reply,'id')||
        !(Object.hasOwn(reply,'result')||Object.hasOwn(reply,'error')))throw new ServiceError('BAD_FRAME')
      scopedDenial=frame.op==='review_queue'&&exact(reply,['id','error'])&&
        reply.id===frame.id&&reply.error==='FORBIDDEN'
      return localReply(frame,reply)
    }catch(error){
      // A publication can have no review grant while its directory and
      // history remain readable. A revoked connection still retires all.
      if(scopedDenial&&!grant.aborted&&error instanceof ServiceError&&error.code==='FORBIDDEN')
        throw error
      const code=error instanceof ServiceError?error.code:error instanceof Error?error.message:error
      if(grant.aborted||code==='UNAUTHORIZED'||code==='FORBIDDEN'){
        close()
        throw new ServiceError('FORBIDDEN')
      }
      throw error instanceof ServiceError?error:new ServiceError('UNAVAILABLE')
    }
  }
  return {
    async reviewQueue(args,signal){
      const socket=connection()
      check(signal,socket)
      if((!exact(args,['workspace','release'])&&!exact(args,['workspace','release','cursor']))||
        !identifier(args.release))throw new ServiceError('BAD_QUERY')
      if(args.workspace!==workspace)throw new ServiceError('FORBIDDEN')
      const {release}=args
      const {chain,cursor}=begin(socket,'review_queue',release,args)
      if(cursor===undefined){
        views.delete(release)
        if(views.size>=8)views.delete(views.keys().next().value!)
        views.set(release,{chain,writable:new Set()})
      }
      const view=views.get(release)
      if(!view||view.chain!==chain)throw new ServiceError('BAD_CURSOR')
      try{
        const result=await receive({id:id(),op:'review_queue',
          args:cursor===undefined?{workspace,release}:{workspace,release,cursor}},signal,socket)
        check(signal,socket)
        if(views.get(release)!==view)throw new ServiceError('CANCELLED')
        if(!('candidates' in result)||result.candidates.length>10||
          (cursor!==undefined&&!result.candidates.length))throw new ServiceError('BAD_FRAME')
        const rows=result.candidates.map(reviewCandidate)
        view.revision??=rows[0]?.revision
        if(rows.some(row=>row.revision!==view.revision))throw new ServiceError('BAD_FRAME')
        finish(chain,rows.map(row=>row.proposal),result.next_cursor)
        for(const row of rows)if(row.writable)view.writable.add(row.proposal)
        return {release,candidates:[...result.candidates],next_cursor:result.next_cursor}
      }catch(error){
        if(views.get(release)===view)views.delete(release)
        throw error
      }
    },
    async reviewDecide(args,signal){
      const socket=connection()
      check(signal,socket)
      if(!exact(args,['workspace','release','revision','decision'])||!identifier(args.release)||
        !identifier(args.revision)||typeof args.decision!=='string'||
        !/^[0-9a-f]{64}:(confirm|reject)$/.test(args.decision))throw new ServiceError('BAD_QUERY')
      if(args.workspace!==workspace)throw new ServiceError('FORBIDDEN')
      const {release,revision,decision}=args
      const proposal=decision.slice(0,64)
      const view=views.get(release)
      if(!view||view.chain.socket!==socket||view.revision!==revision)throw new ServiceError('STALE_PARENT')
      const key=JSON.stringify([release,proposal])
      if(deciding.has(key))throw new ServiceError('BUSY')
      // The server rechecks the human grant and revision at commit. A lost
      // response must never trigger an automatic second submission.
      if(!view.writable.delete(proposal))throw new ServiceError('FORBIDDEN')
      deciding.add(key)
      try{
        const result=await receive({id:id(),op:'review_decide',args:{workspace,release,revision,decision}},signal,socket)
        check(signal,socket)
        if(!('job_id' in result)||!token(result.job_id))throw new ServiceError('BAD_FRAME')
        return {job_id:result.job_id}
      }catch(error){
        if(error instanceof ServiceError&&error.code==='STALE_PARENT'&&views.get(release)===view)
          views.delete(release)
        throw error
      }finally{
        deciding.delete(key)
        const current=views.get(release)
        if(current?.chain.socket===socket&&current.revision===revision)current.writable.delete(proposal)
      }
    },
    async symbol(args,signal){
      const socket=connection()
      check(signal,socket)
      if(!exact(args,['workspace','release','symbol'])||!identifier(args.release)||
        !natural(args.symbol)||args.symbol.length>128)throw new ServiceError('BAD_QUERY')
      if(args.workspace!==workspace)throw new ServiceError('FORBIDDEN')
      const {release,symbol}=args
      const result=await receive({id:id(),op:'symbol',args:{workspace,release,symbol}},signal,socket)
      check(signal,socket)
      if(!('location' in result)||!identifier(result.label))throw new ServiceError('BAD_FRAME')
      symbolLocation(result.location)
      return {release,label:result.label,location:result.location}
    },
    async compare(args,signal){
      const socket=connection()
      check(signal,socket)
      const keys=['workspace','release','other_release']
      if((!exact(args,keys)&&!exact(args,[...keys,'cursor']))||!identifier(args.release)||
        !identifier(args.other_release)||args.release===args.other_release)throw new ServiceError('BAD_QUERY')
      if(args.workspace!==workspace)throw new ServiceError('FORBIDDEN')
      const {release,other_release}=args
      const {chain,cursor}=begin(socket,'compare',JSON.stringify([release,other_release]),args)
      const pair={workspace,release,other_release}
      const result=await receive({id:id(),op:'compare',
        args:cursor===undefined?pair:{...pair,cursor}},signal,socket)
      check(signal,socket)
      if(!('differences' in result)||(!result.differences.length&&chain.tokens.size))
        throw new ServiceError('BAD_FRAME')
      finish(chain,result.differences,result.next_cursor)
      return {release,other_release,differences:[...result.differences],next_cursor:result.next_cursor}
    },
    async overview(args,signal){
      const socket=connection()
      check(signal,socket)
      if(!exact(args,['workspace','release'])||!identifier(args.release))throw new ServiceError('BAD_QUERY')
      if(args.workspace!==workspace)throw new ServiceError('FORBIDDEN')
      const release=args.release
      const result=await receive({id:id(),op:'overview',args:{workspace,release}},signal,socket)
      check(signal,socket)
      if(!('summary' in result))throw new ServiceError('BAD_FRAME')
      // Candidate totals are not pending decisions, and generation numbers
      // are not task identifiers. The catalog has no per-mount metadata.
      return {workspace,release,mounts:[],pending:null,target:null,publication:summary(result.summary)}
    },
    history:{
      subscribe(){return ()=>{}},
      async history(args,signal){
        const socket=connection()
        check(signal,socket)
        if(!exact(args,['workspace'])&&!exact(args,['workspace','cursor']))throw new ServiceError('BAD_QUERY')
        if(args.workspace!==workspace)throw new ServiceError('FORBIDDEN')
        const {chain,cursor}=begin(socket,'history',workspace,args)
        const result=await receive({id:id(),op:'history',args:cursor===undefined?{workspace}:{workspace,cursor}},signal,socket)
        check(signal,socket)
        if(!('releases' in result))throw new ServiceError('BAD_FRAME')
        const {releases,next_cursor:next}=result
        if(!releases.length)throw new ServiceError('BAD_FRAME')
        finish(chain,releases,next)
        return {workspace,releases:[...releases],next_cursor:next,
          details:new Map(releases.map(r=>[r,{unavailable:true}] as const))}
      },
    },
  }
}
