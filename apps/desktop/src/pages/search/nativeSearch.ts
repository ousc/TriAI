import {ServiceError} from '../../api/contracts'
import {errors} from '../../api/generated'
import type {SearchHit, SearchHost, SearchRequest, SearchResult} from './SearchPage'

export type SearchRead=SearchHost['search']
export type SearchFrame={id:string;op:'publication_search';args:SearchRequest}
const token=(s:unknown):s is string=>typeof s==='string'&&/^[0-9a-f]{64}$/.test(s)
const name=(s:unknown):s is string=>typeof s==='string'&&!!s.trim()&&
  new TextEncoder().encode(s).length<=4096&&!/[\p{Cc}\p{Cs}\ufffd]/u.test(s)
const source=(s:unknown):s is SearchHit['origin']=>s==='code'||s==='document'||s==='runtime'
function fields(x:unknown,keys:string[]):x is Record<string,unknown>{
  return !!x&&typeof x==='object'&&!Array.isArray(x)&&Object.keys(x).length===keys.length&&
    keys.every(k=>Object.hasOwn(x,k))
}

// Do not send nulls, undefined fields or arbitrary properties on the
// private bridge. The cursor is single-use and belongs to this exact query.
export function queryFor(workspace:string, request:SearchRequest){
  const {release,text,mode,origin,repository,cursor}=request
  if(request.workspace!==workspace)throw new ServiceError('FORBIDDEN')
  if(!name(release)||!name(text)||text!==text.trim()||new TextEncoder().encode(text).length>512||
    (mode!=='exact'&&mode!=='hybrid')||
    (origin!==undefined&&!source(origin))||(repository!==undefined&&!name(repository)))
    throw new ServiceError('BAD_QUERY')
  if(cursor!==undefined&&!token(cursor))throw new ServiceError('BAD_CURSOR')
  const args:SearchRequest={workspace,release,text,mode}
  if(repository!==undefined)args.repository=repository
  if(origin!==undefined)args.origin=origin
  const scope=JSON.stringify(args)
  if(cursor!==undefined)args.cursor=cursor
  return {scope,args}
}

export function searchReply({id,args}:SearchFrame,reply:unknown):SearchResult{
  if(fields(reply,['id','error'])&&reply.id===id){
    throw new ServiceError(errors.find(code=>code===reply.error)??'BAD_FRAME')
  }
  if(!fields(reply,['id','result'])||reply.id!==id)throw new ServiceError('BAD_FRAME')
  const r=reply.result
  if(!fields(r,['workspace','release','items','next_cursor','channels','coverage'])||
    r.workspace!==args.workspace||r.release!==args.release||!Array.isArray(r.items)||r.items.length>10||
    (r.next_cursor!==null&&!token(r.next_cursor))||
    (r.coverage!=='partial'&&(r.coverage!=='unknown'||r.items.length!==0||r.next_cursor!==null))||
    !fields(r.channels,['text','vector']))throw new ServiceError('BAD_FRAME')
  const {workspace,release}=args
  const descriptor=(data:unknown,vector:boolean)=>{
    if(data===null)return null
    if(args.mode!=='hybrid'||!fields(data,['workspace','release','generation','tokenizer','chunker',
      ...(vector?['model','dimensions','distance']:[])])||data.workspace!==workspace||data.release!==release||
      !name(data.generation)||!name(data.tokenizer)||!name(data.chunker))throw new ServiceError('BAD_FRAME')
    return {workspace,release,generation:data.generation,tokenizer:data.tokenizer,chunker:data.chunker}
  }
  const text=descriptor(r.channels.text,false)
  const raw=r.channels.vector
  const base=descriptor(raw,true)
  let vector=null
  if(base){
    const data=raw as Record<string,unknown>
    if(!name(data.model)||!name(data.distance)||typeof data.dimensions!=='number'||
      !Number.isSafeInteger(data.dimensions)||data.dimensions<1)throw new ServiceError('BAD_FRAME')
    vector={...base,model:data.model,distance:data.distance,dimensions:data.dimensions}
  }
  const channels={text,vector}
  const items=r.items.map((item:unknown):SearchHit=>{
    const keys=['workspace','release','repository','origin','entity','fragment','label','excerpt','reason','score','channel']
    if((!fields(item,keys)&&!fields(item,[...keys,'generation']))||item.workspace!==workspace||item.release!==release||
      !name(item.repository)||!source(item.origin)||
      (args.repository!==undefined&&args.repository!==item.repository)||
      (args.origin!==undefined&&args.origin!==item.origin)||!token(item.fragment)||
      typeof item.entity!=='string'||!/^(0|[1-9][0-9]*)$/.test(item.entity)||
      !name(item.reason)||!name(item.label)||typeof item.excerpt!=='string'||!item.excerpt.trim()||
      new TextEncoder().encode(item.excerpt).length>4096||
      /[\p{Cc}\p{Cs}\ufffd]/u.test(item.excerpt.replace(/[\t\r\n]/g,''))||
      typeof item.score!=='number'||!Number.isFinite(item.score)||item.score<=0)
      throw new ServiceError('BAD_FRAME')
    const hit={workspace,release,repository:item.repository,origin:item.origin,
      entity:item.entity,fragment:item.fragment,reason:item.reason,label:item.label,
      excerpt:item.excerpt,score:item.score}
    if(item.channel==='exact'){
      if(!item.excerpt.includes(args.text)||item.score!==1||Object.hasOwn(item,'generation'))
        throw new ServiceError('BAD_FRAME')
      return {...hit,channel:'exact'}
    }
    if((item.channel!=='text'&&item.channel!=='vector')||!name(item.generation)||
      channels[item.channel]?.generation!==item.generation)throw new ServiceError('BAD_FRAME')
    return {...hit,channel:item.channel,generation:item.generation}
  })
  return {workspace,release,coverage:r.coverage,channels,items,next_cursor:r.next_cursor}
}
