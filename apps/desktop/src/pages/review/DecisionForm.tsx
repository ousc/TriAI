import {Button as UiButton} from '../../components/ui/Button'
import { Textarea } from '../../components/ui/Fields'
import { useLayoutEffect, useRef, useState, type ReactNode } from 'react'
import { ServiceError, type Release } from '../../api/contracts'
import { Notice } from '../../ui/Controls'
import { same } from '../pinned'
import { ReviewActions, ReviewHunk, type ReviewAction } from '../../components/kokonutui/ai-diff-review'

export type Action = ReviewAction
export type Target = Release & {
  snapshot:string; fragment:string; claim:string; item:string; task:string
  revision:string; previous?:string
}
export type DecisionAccess = Target & {allowed:readonly Action[]}
export type DecisionHost = {
  check:(target:Target,signal:AbortSignal)=>Promise<DecisionAccess>
  // The host compares revision and decision identity atomically with the write.
  submit:(request:Target & {action:Action; reason:string},signal:AbortSignal)=>Promise<{
    workspace:string; parent:string; release:string; decision:string
  }>
}
function matches(target:Target,fresh:DecisionAccess) {
  return same(target,fresh) && target.snapshot===fresh.snapshot && target.fragment===fresh.fragment &&
    target.claim===fresh.claim && target.item===fresh.item && target.task===fresh.task &&
    target.previous===fresh.previous && target.revision===fresh.revision
}
export type DecisionReceipt = Release & {decision:string; action:Action}
type Props={
  target:Target;allowed:readonly Action[];host?:DecisionHost;original:string;proposal:string
  readback?:(receipt:DecisionReceipt)=>ReactNode
}
export function DecisionForm(props:Props) {
  const {target,allowed,host}=props
  const options = (['confirm','reject','withdraw'] as const).filter(action=>
    allowed.includes(action) && (action!=='withdraw'||!!target.previous))
  // A changed grant or candidate must not inherit the previous draft or receipt.
  const identity=JSON.stringify([target.workspace,target.release,target.revision,target.snapshot,
    target.fragment,target.claim,target.item,target.task,target.previous,host?options:[]])
  return <DecisionSession key={identity} {...props} allowed={options}/>
}
function DecisionSession({target,allowed:options,host,original,proposal,readback}:Props) {
  const [reason,setReason]=useState('')
  const [status,setStatus]=useState('')
  const [receipt,setReceipt]=useState<DecisionReceipt>()
  const [reading,setReading]=useState(false)
  const [locked,setLocked]=useState(false)
  const [busy,setBusy]=useState(false)
  const [retry,setRetry]=useState<Action>()
  const active=useRef<AbortController|null>(null)
  const owner=useRef(host)
  useLayoutEffect(()=>{
    if(owner.current!==host) {
      owner.current=host
      setReason('');setStatus('');setBusy(false);setLocked(false);setRetry(undefined);setReceipt(undefined);setReading(false)
    }
    return ()=>{
      active.current?.abort()
      active.current=null
    }
  },[host])
  async function submit(action:Action,recheck=false) {
    if (!host || active.current || (locked && !recheck) || !options.includes(action) || !reason.trim()) return
    const controller = new AbortController()
    active.current=controller
    setBusy(true);setStatus('');setReceipt(undefined)
    try {
      const fresh=await host.check(target,controller.signal)
      if (controller.signal.aborted) return
      if (!matches(target,fresh)) {
        setStatus('候选版本已变更 · 草稿已保留')
        setRetry(action)
        setLocked(true)
        return
      }
      if (!fresh.allowed.includes(action)) throw new ServiceError('FORBIDDEN')
      if(recheck){
        setRetry(undefined)
        setLocked(false)
        setStatus('版本与权限已复核 · 待确认草稿')
        return
      }
      const result=await host.submit({...target,action,reason:reason.trim()},controller.signal)
      if (controller.signal.aborted) return
      setLocked(true)
      if (result.workspace!==target.workspace || result.parent!==target.release ||
          typeof result.release!=='string'||!result.release.trim()||result.release===target.release ||
          typeof result.decision!=='string'||!result.decision.trim()||result.decision===target.previous) {
        setStatus('提交未确认')
        return
      }
      setReason('')
      setReceipt({workspace:target.workspace,release:result.release,decision:result.decision,action})
      setStatus('已记录决定 '+result.decision+' · 新发布 '+result.release)
    } catch(error) {
      if (controller.signal.aborted) return
      const code=error instanceof ServiceError && error.code
      if (code==='FORBIDDEN'||code==='UNAUTHORIZED') {
        setRetry(action)
        setLocked(true);setStatus('无权提交')
      } else if (code==='STALE_PARENT') {
        setRetry(action)
        setLocked(true);setStatus('版本冲突 · 草稿已保留')
      } else {
        setRetry(action)
        setLocked(true);setStatus('提交未确认')
      }
    } finally {
      if (!controller.signal.aborted) { active.current=null;setBusy(false) }
    }
  }
  return <div>
    <ReviewHunk original={original} proposal={proposal}/>
    <small>任务 {target.task} · 候选 {target.item} · 修订 {target.revision}
      {target.previous && ' · 原决定 '+target.previous}</small>
    {host && options.length ? <>
      <label>审核理由<Textarea className="field" value={reason} readOnly={busy||locked}
        onChange={event=>setReason(event.target.value)}/></label>
      <ReviewActions allowed={options} disabled={busy||locked||!reason.trim()}
        onDecision={action=>void submit(action)}/>
      {retry && options.includes(retry) && <UiButton disabled={busy} onClick={()=>void submit(retry,true)}>复核版本与权限</UiButton>}
    </> : <Notice>只读</Notice>}
    {(busy||status) && <p role="status" className={receipt&&!busy?'tri-review-receipt':undefined}>{busy?'处理中':status}</p>}
    {receipt&&!busy&&readback&&<>
      <UiButton type="button" aria-expanded={reading} onClick={()=>setReading(!reading)}>
        {reading?'收起裁定':'核对新发布'}
      </UiButton>
      {reading&&readback(receipt)}
    </>}
  </div>
}
