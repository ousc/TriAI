import {ServiceError} from '../../api/contracts'
import {errors} from '../../api/generated'

export type SyncScope={workspace:string;repository:string}
export type Tracking={tracking:string;selection:{branch:string}|{commit:string};profile:string;dependencies:string}
export type Policy={enabled:boolean;paused:boolean;interval_seconds:number}
export type SyncCommand=({action:'configure'} & Policy)|{action:'sync'|'cancel'}|
  ({action:'track'|'rebind'} & Tracking)|{action:'untrack'|'set_default';tracking:string}
export type SyncRequest=SyncScope & ({action:'status'}|({revision:string}&SyncCommand))
export const failureLabels={
  OFFLINE:'网络不可用',FORBIDDEN:'仓库授权失效',BUILD_FAILED:'构建失败',
  INTERNAL:'后台同步失败',MISSING:'引用失联',CANCELLED:'同步已取消',
}
type Outcome={last_success:string|null;failure:keyof typeof failureLabels|null}
export type TrackedBranch=Tracking & Outcome & {
  generation:string;remote_commit:string|null;published_commit:string|null;release:string|null;missing:boolean
}
export type SyncStatus=SyncScope & Policy & Outcome & {
  revision:string;running:boolean;manual_pending:boolean;default_tracking:string|null;next_sync:string|null;branches:TrackedBranch[]
}
// The transport owns the authorized repository_sync envelope. Never send
// management frames through the read-only service or infer IDs from R01.
export interface SyncHost {
  request(args:SyncRequest,signal:AbortSignal):Promise<SyncStatus>
}

const decimal=(value:unknown)=>typeof value==='string'&&/^(0|[1-9][0-9]{0,19})$/.test(value)&&BigInt(value)<=18446744073709551615n
function exact(value:unknown,fields:string[]) {
  return !!value&&typeof value==='object'&&!Array.isArray(value)&&
    Object.keys(value).length===fields.length&&fields.every(key=>Object.hasOwn(value,key))
}
export const validId=(value:string)=>typeof value==='string' && /^[\p{L}\p{N}_.-]+$/u.test(value)
  && value!=='.' && value!=='..' && new TextEncoder().encode(value).length<=128
const commit=(value:string)=>typeof value==='string'&&/^(?:[0-9a-f]{40}|[0-9a-f]{64})$/.test(value)
export const validBranch=(value:string)=>typeof value==='string'&&!!value&&!value.startsWith('-')&&
  !value.startsWith('refs/')&&value!=='HEAD'&&!/\p{Cc}/u.test(value)&&new TextEncoder().encode(value).length<=1024&&
  !value.endsWith('.')&&!value.includes('..')&&!value.includes('@{')&&value!=='@'&&
  !/[\u0000-\u0020\u007f~^:?*\[\\]/.test(value)&&value.split('/').every(part=>
    !!part&&!part.startsWith('.')&&!part.endsWith('.lock'))
export function validTracking(t:Tracking) {
  return validId(t.tracking)&&validId(t.profile)&&validId(t.dependencies)&&!!t.selection&&typeof t.selection==='object'&&
    ('branch' in t.selection ? exact(t.selection,['branch'])&&validBranch(t.selection.branch):
      exact(t.selection,['commit'])&&commit(t.selection.commit))
}
function validOutcome(item:Outcome){
  return (item.last_success===null||decimal(item.last_success))&&
    (item.failure===null||(typeof item.failure==='string'&&Object.hasOwn(failureLabels,item.failure)))
}

export function checkStatus(scope:SyncScope,s:SyncStatus,previous?:SyncStatus) {
  if(!exact(s,['workspace','repository','revision','enabled','paused','interval_seconds','running','manual_pending',
    'default_tracking','last_success','next_sync','failure','branches'])||
    s.workspace!==scope.workspace||s.repository!==scope.repository||!decimal(s.revision)||
    !Number.isSafeInteger(s.interval_seconds)||s.interval_seconds<1||s.interval_seconds>31536000||typeof s.enabled!=='boolean'||
    typeof s.paused!=='boolean'||typeof s.running!=='boolean'||typeof s.manual_pending!=='boolean'||!validOutcome(s)||
    (s.next_sync!==null&&!decimal(s.next_sync))||!Array.isArray(s.branches)||
    s.branches.some(b=>!exact(b,['tracking','selection','profile','dependencies','generation','remote_commit',
      'published_commit','release','missing','last_success','failure']))||
    new Set(s.branches.map(b=>b.tracking)).size!==s.branches.length||
    (s.default_tracking!==null&&!s.branches.some(b=>b.tracking===s.default_tracking))||
    s.branches.some(b=>!validTracking(b)||!validOutcome(b)||!decimal(b.generation)||
      typeof b.missing!=='boolean'||(b.remote_commit!==null&&!commit(b.remote_commit))||
      (b.published_commit!==null&&!commit(b.published_commit))||
      (b.published_commit===null)!==(b.release===null)||
      (b.release!==null&&(typeof b.release!=='string'||!b.release.trim()||/\p{Cc}|\ufffd/u.test(b.release)))))
    throw new ServiceError('BAD_FRAME')
  if(previous && BigInt(s.revision)<BigInt(previous.revision)) throw new ServiceError('STALE_PARENT')
  return s
}

function validRequest(args:SyncRequest) {
  const scope=['workspace','repository','action']
  if(args.action==='status') return exact(args,scope)
  if(!decimal(args.revision)) return false
  const keys=[...scope,'revision']
  switch(args.action) {
    case 'sync':
    case 'cancel':return exact(args,keys)
    case 'configure':return exact(args,[...keys,'enabled','paused','interval_seconds'])&&
      typeof args.enabled==='boolean'&&typeof args.paused==='boolean'&&Number.isSafeInteger(args.interval_seconds)&&
      args.interval_seconds>=1&&args.interval_seconds<=31536000
    case 'untrack':
    case 'set_default':return exact(args,[...keys,'tracking'])&&validId(args.tracking)
    case 'track':
    case 'rebind':return exact(args,[...keys,'tracking','selection','profile','dependencies'])&&validTracking(args)
    default:return false
  }
}
export type SyncFrame={id:string;op:'repository_sync';args:SyncRequest}
export function createSyncHost(workspace:string,send:(frame:SyncFrame,signal:AbortSignal)=>Promise<unknown>,initial=0n):SyncHost & {workspace:string} {
  let counter=initial
  return {workspace,async request(args,signal) {
    if (signal.aborted) throw new ServiceError('CANCELLED')
    if (args.workspace!==workspace||!validId(workspace)||!validId(args.repository)) throw new ServiceError('FORBIDDEN')
    if(!validRequest(args)) throw new ServiceError('BAD_QUERY')
    const id='sync-'+String(++counter)
    const reply=await send({id,op:'repository_sync',args:structuredClone(args)},signal)
    if(signal.aborted) throw new ServiceError('CANCELLED')
    if(!reply||typeof reply!=='object'||!('id' in reply)||reply.id!==id||Object.keys(reply).length!==2)
      throw new ServiceError('BAD_FRAME')
    if('error' in reply) throw new ServiceError(errors.find(code=>code===reply.error)??'BAD_FRAME')
    if(!('result' in reply)) throw new ServiceError('BAD_FRAME')
    try {return checkStatus(args,reply.result as SyncStatus)}
    catch {throw new ServiceError('BAD_FRAME')}
  }}
}
