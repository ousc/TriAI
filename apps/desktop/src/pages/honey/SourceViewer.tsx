import {Button as UiButton} from '../../components/ui/Button'
import { useEffect, useLayoutEffect, useState } from 'react'
import type { Release } from '../../api/contracts'
import { Notice } from '../../ui/Controls'
import { same } from '../pinned'
import { useRevoked } from './grant'
import { HoneyPulse } from './HoneyPulse'
import { ChevronDown } from 'lucide-react'

const kinds = {code:'源码',document:'文档',runtime:'运行记录'}
export type Anchor = {
  kind:keyof typeof kinds; object:string; revision:string; location:string
  start:string; end:string
}
type Request = Release & {honey_id:string; anchor:Anchor; contextPages:number}
export type Slice = Release & {
  honey_id:string; object:string; revision:string; offset:string; size:string
  bytes:Uint8Array; more:boolean
}
export type Archive = {
  grant:AbortSignal
  // Each page widens one contiguous UTF-8 window around the original span.
  read:(request:Request,signal:AbortSignal)=>Promise<Slice>
}
const decimal = (s:string)=>{
  if (typeof s!=='string' || !/^(0|[1-9][0-9]*)$/.test(s)) throw Error()
  return BigInt(s)
}
type Bytes = {offset:bigint; size:bigint; bytes:Uint8Array}
// The private R04/R18 bridges return the exact authorized interval only.
// Count its UTF-8 bytes without normalizing CRLF or stripping a leading BOM.
export function ByteRange({offset,text}:{offset:string;text:string}){
  const end=decimal(offset)+BigInt(new TextEncoder().encode(text).length)
  return <small>字节 [{offset}, {end.toString()})</small>
}
function decode(request:Request, result:Slice, previous?:Bytes) {
  const {anchor,honey_id}=request
  if (!same(request,result) || honey_id!==result.honey_id || anchor.object!==result.object ||
      anchor.revision!==result.revision || typeof result.more!=='boolean' ||
      !ArrayBuffer.isView(result.bytes) || Object.prototype.toString.call(result.bytes)!=='[object Uint8Array]') throw Error()
  const bytes=Uint8Array.from(result.bytes)
  const start=decimal(anchor.start), end=decimal(anchor.end)
  const offset=decimal(result.offset), size=decimal(result.size)
  const limit=offset+BigInt(bytes.length)
  if (start<offset || start>end || end>limit || limit>size ||
      (result.more && offset===0n && limit===size)) throw Error()
  if (previous) {
    const oldEnd=previous.offset+BigInt(previous.bytes.length)
    if (size!==previous.size || offset>previous.offset || limit<oldEnd ||
        (offset===previous.offset && limit===oldEnd)) throw Error()
    const shift=Number(previous.offset-offset)
    if (!previous.bytes.every((b,i)=>b===bytes[shift+i])) throw Error()
  }
  // Decode regions separately so a span splitting a UTF-8 scalar cannot
  // silently acquire a replacement character or shift the highlight.
  const lo=Number(start-offset), hi=Number(end-offset)
  const text=(data:Uint8Array)=>new TextDecoder('utf-8',{fatal:true,ignoreBOM:true}).decode(data)
  return {before:text(bytes.subarray(0,lo)),match:text(bytes.subarray(lo,hi)),
    after:text(bytes.subarray(hi)),more:result.more,window:{offset,size,bytes}}
}

type Props = {context:Release; honey_id:string; anchor:Anchor; archive:Archive}
type Page = {archive:Archive;grant:AbortSignal;index:number;previous?:Bytes}
function Window({context,honey_id,anchor,archive}:Props) {
  const {grant}=archive
  const [page,expand]=useState<Page>()
  const current=page?.archive===archive && page.grant===grant ? page : undefined
  const contextPages=current?.index??0
  const [result,setResult]=useState<Page & {value:ReturnType<typeof decode>|false}>()
  const revoked=useRevoked(grant)
  useLayoutEffect(()=>{
    // Do not resume a cached context window after leaving and returning to
    // a host, even if it reuses the same archive object.
    setResult(undefined)
    expand(undefined)
  },[archive,grant])
  useEffect(()=>{
    if (revoked || grant.aborted) {setResult(undefined);expand(undefined);return}
    const controller=new AbortController()
    const abort=()=>controller.abort()
    grant.addEventListener('abort',abort)
    async function load() {
      const request={workspace:context.workspace,release:context.release,honey_id,anchor:{...anchor},contextPages}
      const tag={archive,grant,index:contextPages}
      try {
        if (![request.workspace,request.release,honey_id,anchor.object,anchor.revision].every(v=>typeof v==='string'&&v.trim()) ||
            !Object.hasOwn(kinds,anchor.kind) || decimal(anchor.start)>decimal(anchor.end)) throw Error()
        const slice=await archive.read({...request,anchor:{...request.anchor}},controller.signal)
        if (controller.signal.aborted || grant.aborted) return
        setResult({...tag,value:decode(request,slice,current?.previous)})
      } catch {
        if (!controller.signal.aborted && !grant.aborted) setResult({...tag,value:false})
      }
    }
    void load()
    return ()=>{abort();grant.removeEventListener('abort',abort)}
  },[context.workspace,context.release,anchor,honey_id,archive,grant,current,contextPages,revoked])
  const value=result?.archive===archive && result.grant===grant && result.index===contextPages ? result.value : undefined
  if (revoked) return <Notice tone="error">原文授权已撤销</Notice>
  if (value===false) return <Notice tone="error">无法读取归档片段</Notice>
  if (!value) return <Notice>读取归档…</Notice>
  return <div>
    <small><HoneyPulse active={contextPages===0 && value.match.length>0}/>{kinds[anchor.kind]} · {anchor.object} · {anchor.revision} · {anchor.location} · 字节 [{anchor.start}, {anchor.end})</small>
    <pre role="region" tabIndex={0} aria-label={kinds[anchor.kind]+'原文 · '+anchor.location}>
      {value.before}<mark style={{textDecoration:'underline'}}>{value.match}</mark>{value.after}
    </pre>
    {value.more && <UiButton onClick={()=>expand({archive,grant,index:contextPages+1,previous:value.window})}>
      <ChevronDown aria-hidden/>展开上下文</UiButton>}
  </div>
}
export function SourceViewer(props:Props) {
  return <Window key={JSON.stringify([props.context,props.honey_id,props.anchor])} {...props}/>
}
