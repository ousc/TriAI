import {ServiceError} from './contracts'
import {documentRows,type DocumentRow} from '../pages/knowledge/documentProjection'
import {localReply,type LocalFrame} from './local'
import type {LocalInput,LocalOutput} from './local.generated'
import type {ReadOverview,Summary} from '../pages/overview/Overview'
import type {HistoryHost} from '../pages/versions/ReleasePicker'
import {historyDetails,watchHead} from '../pages/versions/nativeHistory'
import {queryFor,searchReply,type SearchRead,type SearchFrame} from '../pages/search/nativeSearch'

export type PublicationFrame=LocalFrame<'overview'>|LocalFrame<'history'>|LocalFrame<'symbol'>|LocalFrame<'compare'>
  |LocalFrame<'review_queue'>|LocalFrame<'review_decide'>|SearchFrame
export type PublicationRead<K extends 'symbol'|'compare'>=(args:LocalInput[K],signal:AbortSignal)=>Promise<LocalOutput[K]>
export type ReviewPort<K extends 'review_queue'|'review_decide'>=(args:LocalInput[K],signal:AbortSignal)=>Promise<LocalOutput[K]>
type Send=(frame:PublicationFrame,signal:AbortSignal)=>Promise<unknown>
type Readers={
  search:SearchRead
  overview:ReadOverview;history:HistoryHost;symbol:PublicationRead<'symbol'>;compare:PublicationRead<'compare'>
  reviewQueue:ReviewPort<'review_queue'>;reviewDecide:ReviewPort<'review_decide'>
}
type Chain={socket:AbortSignal;pool:'history'|'compare'|'review_queue'|'publication_search';scope:string;seen:Set<string>;tokens:Set<string>}
type ReviewView={chain:Chain;revision?:string;writable:Map<string,{withdrawal?:string;job?:string}>;complete:boolean}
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

function projection(raw:string,fields:string[],...optional:string[]){
  if(typeof raw!=='string')throw new ServiceError('BAD_FRAME')
  let s:unknown
  try{s=JSON.parse(raw)}catch{throw new ServiceError('BAD_FRAME')}
  for(const field of optional)if(s&&typeof s==='object'&&Object.hasOwn(s,field))fields=[...fields,field]
  // These projections are flat. Count separators outside strings as well as
  // decoded keys so JSON.parse cannot silently overwrite a duplicate.
  if(!exact(s,fields)||raw.replace(/"(?:[^"\\]|\\.)*"/gu,'').split(':').length!==fields.length+1)
    throw new ServiceError('BAD_FRAME')
  return s
}

export type SymbolBinding={target:string;scope:string;module:string;kind:'declaration'|'reference';signature:string|null;documents:DocumentRow[]}
export function symbolLocation(raw:string):{file:string;start:string;end:string;bindings?:SymbolBinding[]}{
  const row=projection(raw,['file','start','end'],'bindings')
  const {file,start,end}=row
  // Compare canonical decimal strings without narrowing arbitrary Nat values.
  if(!natural(file)||!natural(start)||!natural(end)||start.length>end.length||
    (start.length===end.length&&start>end))throw new ServiceError('BAD_FRAME')
  if(!Object.hasOwn(row,'bindings'))return {file,start,end}
  if(typeof row.bindings!=='string'||row.bindings.length>393216)throw new ServiceError('BAD_FRAME')
  let bindings:unknown
  try{bindings=JSON.parse(row.bindings)}catch{throw new ServiceError('BAD_FRAME')}
  if(!Array.isArray(bindings)||!bindings.length||bindings.length>32)throw new ServiceError('BAD_FRAME')
  const seen=new Set<string>()
  return {file,start,end,bindings:bindings.map((entry):SymbolBinding=>{
    if(!Array.isArray(entry)||(entry.length!==5&&entry.length!==6))throw new ServiceError('BAD_FRAME')
    const [target,scope,module,kind,signature,docs=[]]=entry
    if(!natural(target)||!natural(scope)||!natural(module)||seen.has(target+':'+scope)||
      (kind!=='declaration'&&kind!=='reference')||signature!==null&&(kind!=='declaration'||
      typeof signature!=='string'||!signature.trim()||new TextEncoder().encode(signature).length>4096||
      /[\p{Cc}\p{Cs}]/u.test(signature.replace(/[\t\r\n]/g,''))))throw new ServiceError('BAD_FRAME')
    seen.add(target+':'+scope)
    return {target,scope,module,kind,signature,documents:documentRows(docs)}
  })}
}

export type ReviewCandidate={
  proposal:string;revision:string;fragment:string;claim:string;item:string;task:string
  status:'pending'|'confirmed'|'rejected'|'conflict'|'withdrawn';writable:boolean;withdrawal?:string
  scopes?:ReviewScope[]
}
export type ReviewScope={proposal:string;snapshot:string;covered:boolean;certificate:string|null
  applicable:boolean|null;r68:boolean;r69:boolean;detail?:ReviewDetail;history:ReviewEvent[]}
type Pair=[string,string]
export type ReviewEvent={
  revision:string;args:[string,string,string,string,string,string,string]
  vote:'published'|'rejected'|'proposal';polarity:0|1|2|3;valid:boolean;reconsider:boolean;conflict:boolean
  alternatives:Pair[];assumptions:string[];replacements:Pair[];changes:string[];mappings:string[];counters:string[]
  citation?:{doc:string;start:string;end:string;digest:string;text:string}
}
function reviewHistory(raw:unknown):ReviewEvent[]{
  if(raw===null)return []
  if(typeof raw!=='string'||raw.length>65536)throw new ServiceError('BAD_FRAME')
  let entries:unknown
  try{entries=JSON.parse(raw)}catch{throw new ServiceError('BAD_FRAME')}
  if(!Array.isArray(entries)||!entries.length||entries.length>32)throw new ServiceError('BAD_FRAME')
  const ids=(v:unknown):v is string[]=>Array.isArray(v)&&v.every(natural)
  const pairs=(v:unknown):v is Pair[]=>Array.isArray(v)&&v.every(pair=>ids(pair)&&pair.length===2)
  return entries.map((entry):ReviewEvent=>{
    if(!Array.isArray(entry)||entry.length!==14)throw new ServiceError('BAD_FRAME')
    const [revision,args,vote,polarity,valid,reconsider,conflict,alternatives,assumptions,replacements,changes,mappings,quote,counters]=entry
    if(!natural(revision)||!ids(args)||args.length!==7||!['published','rejected','proposal'].includes(vote)||
      ![0,1,2,3].includes(polarity)||typeof valid!=='boolean'||typeof reconsider!=='boolean'||typeof conflict!=='boolean'||
      valid&&(polarity!==1||conflict)||!pairs(alternatives)||!ids(assumptions)||!pairs(replacements)||!ids(changes)||
      !ids(mappings)||!reconsider&&assumptions.length||!ids(counters)||polarity<2&&counters.length)
      throw new ServiceError('BAD_FRAME')
    let citation:ReviewEvent['citation']
    if(quote!==null){
      if(!valid||!Array.isArray(quote)||quote.length!==5)throw new ServiceError('BAD_FRAME')
      const [doc,start,end,digest,text]=quote
      if(!natural(doc)||!decimal(start)||!decimal(end)||!token(digest)||typeof text!=='string'||!text.trim()||
        BigInt(end)-BigInt(start)>16384n||BigInt(end)-BigInt(start)!==BigInt(new TextEncoder().encode(text).length))
        throw new ServiceError('BAD_FRAME')
      citation={doc,start,end,digest,text}
    }
    return {revision,args:args as ReviewEvent['args'],vote,polarity,valid,reconsider,conflict,
      alternatives,assumptions,replacements,changes,mappings,citation,counters}
  })
}
type Preview={object:string;job:string}
type ReviewDetail={original:string;proposed:string;preview?:
  {confirm:Preview;reject:Preview;withdraw?:never}|{withdraw:Preview;confirm?:never;reject?:never}}
function reviewDetail(raw:unknown):ReviewDetail|undefined{
  if(raw===null)return
  if(typeof raw!=='string'||raw.length>131072)throw new ServiceError('BAD_FRAME')
  let data:unknown
  try{data=JSON.parse(raw)}catch{throw new ServiceError('BAD_FRAME')}
  if(!Array.isArray(data)||data.length!==3)throw new ServiceError('BAD_FRAME')
  const [original,proposed,pairs]=data
  for(const part of [original,proposed]){
    if(typeof part!=='string'||!part||new TextEncoder().encode(part).length>16384||
      /[\p{Cc}\p{Cs}]/u.test(part.replace(/[\t\r\n]/g,'')))throw new ServiceError('BAD_FRAME')
  }
  if(pairs===null)return {original,proposed}
  function preview(pair:unknown){
    if(!Array.isArray(pair)||pair.length!==2||!token(pair[0])||!token(pair[1]))throw new ServiceError('BAD_FRAME')
    return {object:pair[0],job:pair[1]}
  }
  if(!Array.isArray(pairs))throw new ServiceError('BAD_FRAME')
  if(pairs.length===1){
    const [pair]=pairs
    if(!Array.isArray(pair)||pair.length!==2||!natural(pair[0])||!token(pair[1]))
      throw new ServiceError('BAD_FRAME')
    return {original,proposed,preview:{withdraw:{object:pair[0],job:pair[1]}}}
  }
  if(pairs.length!==2)throw new ServiceError('BAD_FRAME')
  const confirm=preview(pairs[0]),reject=preview(pairs[1])
  if(confirm.object===reject.object||confirm.job===reject.job)throw new ServiceError('BAD_FRAME')
  return {original,proposed,preview:{confirm,reject}}
}
function frozenScopes(text:unknown):ReviewScope[]{
  if(typeof text!=='string'||text.length>393216)throw new ServiceError('BAD_FRAME')
  let value:unknown
  try{value=JSON.parse(text)}catch{throw new ServiceError('BAD_FRAME')}
  const fields=['proposal','snapshot','covered','certificate','applicable','r68','r69','detail','history']
  if(!Array.isArray(value)||!value.length||value.length>256||
    text.replace(/"(?:[^"\\]|\\.)*"/gu,'').split(':').length!==1+fields.length*value.length)throw new ServiceError('BAD_FRAME')
  const seen=new Set<string>()
  return value.map(entry=>{
    if(!exact(entry,fields))throw new ServiceError('BAD_FRAME')
    const {proposal,snapshot,covered,certificate,applicable,r68,r69}=entry
    if(!token(proposal)||seen.has(proposal)||!natural(snapshot)||typeof covered!=='boolean'||
       !(certificate===null||token(certificate))||!(applicable===null||typeof applicable==='boolean')||
       typeof r68!=='boolean'||typeof r69!=='boolean'||certificate&&!covered||
       r69&&(!certificate||!r68||!applicable))throw new ServiceError('BAD_FRAME')
    seen.add(proposal)
    return {proposal,snapshot,covered,certificate,applicable,r68,r69,detail:reviewDetail(entry.detail),
      history:reviewHistory(entry.history)}
  })
}
export function reviewCandidate(raw:string):ReviewCandidate{
  const fields=['proposal','revision','fragment','claim','item','task','status','writable']
  const row=projection(raw,fields,'scopes','withdrawal')
  const {proposal,revision,fragment,claim,item,task,status,writable,withdrawal}=row
  if(!token(proposal)||!identifier(revision)||!identifier(fragment)||!identifier(claim)||
    !identifier(item)||!identifier(task)||typeof writable!=='boolean'||(writable&&status!=='pending')||
    ('withdrawal' in row&&!natural(withdrawal))||(status==='withdrawn'&&!natural(withdrawal))||
    (status!=='pending'&&status!=='confirmed'&&status!=='rejected'&&status!=='conflict'&&status!=='withdrawn'))
    throw new ServiceError('BAD_FRAME')
  return {proposal,revision,fragment,claim,item,task,status,writable,
    ...(natural(withdrawal)?{withdrawal}:{}),
    ...('scopes' in row?{scopes:frozenScopes(row.scopes)}:{})}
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
      scopedDenial=(frame.op==='review_queue'||frame.op==='publication_search')&&exact(reply,['id','error'])&&
        reply.id===frame.id&&reply.error==='FORBIDDEN'
      if(frame.op==='history'&&exact(reply,['id','result'])&&
        exact(reply.result,['releases','next_cursor','details'])){
        const {releases,next_cursor,details}=reply.result
        const page=localReply<'history'>(frame,{id:reply.id,result:{releases,next_cursor}})
        return {...page,pinnedDetails:historyDetails(page.releases,details)}
      }
      return frame.op==='publication_search'?searchReply(frame,reply):localReply(frame,reply)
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
    async search(request,signal){
      const socket=connection()
      check(signal,socket)
      const {args,scope}=queryFor(workspace,request)
      const {chain}=begin(socket,'publication_search',scope,args)
      const result=await receive({id:id(),op:'publication_search',args},signal,socket)
      check(signal,socket)
      if(!('channels' in result)||args.cursor&&!result.items.length)throw new ServiceError('BAD_FRAME')
      finish(chain,result.items.map(hit=>hit.fragment),result.next_cursor)
      return result
    },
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
        views.set(release,{chain,writable:new Map(),complete:false})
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
        if(rows.some((row,i)=>row.revision!==view.revision||
          row.scopes&&(i!==rows.length-1||result.next_cursor!==null)))throw new ServiceError('BAD_FRAME')
        finish(chain,rows.map(row=>row.proposal),result.next_cursor)
        for(const row of rows)if(row.writable)view.writable.set(row.proposal,{withdrawal:row.withdrawal})
        for(const scope of rows.at(-1)?.scopes??[]){
          const grant=view.writable.get(scope.proposal)
          const preview=scope.detail?.preview
          if(!grant)continue
          if(preview&&preview.withdraw?.object!==grant.withdrawal)throw new ServiceError('BAD_FRAME')
          if(scope.applicable===false)view.writable.delete(scope.proposal)
          else if(preview?.withdraw)grant.job=preview.withdraw.job
        }
        view.complete=result.next_cursor===null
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
        !/^[0-9a-f]{64}:(confirm|reject|withdraw)$/.test(args.decision))throw new ServiceError('BAD_QUERY')
      if(args.workspace!==workspace)throw new ServiceError('FORBIDDEN')
      const {release,revision,decision}=args
      const proposal=decision.slice(0,64)
      const view=views.get(release)
      if(!view||view.chain.socket!==socket||view.revision!==revision)throw new ServiceError('STALE_PARENT')
      const key=JSON.stringify([release,proposal])
      if(deciding.has(key))throw new ServiceError('BUSY')
      // The server rechecks the human grant and revision at commit. A lost
      // response must never trigger an automatic second submission.
      const permission=view.writable.get(proposal)
      if(!permission||!view.complete||(permission.withdrawal!==undefined)!==(decision.slice(65)==='withdraw')||
        permission.withdrawal!==undefined&&!permission.job)
        throw new ServiceError('FORBIDDEN')
      view.writable.delete(proposal)
      deciding.add(key)
      try{
        const result=await receive({id:id(),op:'review_decide',args:{workspace,release,revision,decision}},signal,socket)
        check(signal,socket)
        if(!('job_id' in result)||!token(result.job_id)||permission.job&&permission.job!==result.job_id)
          throw new ServiceError('BAD_FRAME')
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
      subscribe(requested,notify,release,missing){
        if(requested!==workspace||!identifier(release)||grant.aborted)return ()=>{}
        return watchHead(grant,async signal=>{
          const socket=connection()
          check(signal,socket)
          const result=await receive({id:id(),op:'overview',args:{workspace,release}},signal,socket)
          check(signal,socket)
          if(!('summary' in result))throw new ServiceError('BAD_FRAME')
          return summary(result.summary).active_release
        },notify,missing)
      },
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
          details:'pinnedDetails' in result?result.pinnedDetails:historyDetails(releases,undefined)}
      },
    },
  }
}
