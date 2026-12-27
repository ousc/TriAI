import {useEffect,useLayoutEffect,useRef,useState} from 'react'
import {ChevronDown,ClipboardCheck,RefreshCw} from 'lucide-react'
import {ServiceError,type ErrorCode,type Release} from '../../api/contracts'
import type {Management} from '../../api/repositoryManagement'
import {reviewCandidate,type ReviewCandidate as Candidate} from '../../api/publication'
import AIDiffReview,{DiffPages,ReviewActions,type DiffLine} from '../../components/kokonutui/ai-diff-review'
import {Notice} from '../../ui/Controls'
import {Feedback} from '../../ui/feedback/Feedback'
import {useRevoked} from '../honey/grant'
import {useWindow} from '../useWindow'

const states={
  pending:{text:'待审',type:'review'},
  confirmed:{text:'已确认',type:'context'},
  rejected:{text:'已否决',type:'rejected'},
  conflict:{text:'裁定冲突',type:'change'},
} as const satisfies Record<string,DiffLine>
const identity=['proposal','revision','fragment','claim','item','task'] as const
type Action='confirm'|'reject'
type Receipt={row:Candidate;action:Action;job:string}
type QueueRead=NonNullable<Management['reviewQueue']>

function Result({receipt,match}:{receipt:Receipt;match?:Candidate}){
  if(!match||identity.some(key=>receipt.row[key]!==match[key]))
    return <Notice tone="error">未能核对原提议。</Notice>
  if(match.status==='pending')return <Notice>任务已受理，裁定待核对。</Notice>
  if(match.status!==(receipt.action==='confirm'?'confirmed':'rejected'))
    return <Notice tone="error">裁定冲突，请核对当前审核状态。</Notice>
  return <p role="status" className="tri-review-receipt">队列已核对 · 候选 {match.item} · {states[match.status].text}</p>
}

function Queue({context,management,read}:{context:Release;management:Management;read:QueueRead}){
  const {workspace,release}=context
  const [attempt,refresh]=useState(0)
  const [sending,setSending]=useState('')
  const [failure,fail]=useState<ErrorCode>()
  const [receipt,remember]=useState<Receipt>()
  const active=useRef<AbortController|undefined>(undefined)
  useLayoutEffect(()=>()=>active.current?.abort(),[])
  const page=useWindow<Candidate>(['review',workspace,release,String(attempt)],async(cursor,signal)=>{
    const args={workspace,release}
    const result=await read(cursor===undefined?args:{...args,cursor},signal)
    if(result.release!==release||management.grant.aborted)throw new ServiceError('BAD_FRAME')
    const items=result.candidates.map(reviewCandidate)
    if(new Set(items.map(row=>row.proposal)).size!==items.length||
      (result.next_cursor!==null&&!items.length))throw new ServiceError('BAD_FRAME')
    return {items,next_cursor:result.next_cursor,coverage:'complete'}
  },row=>row.proposal)
  const match=receipt&&page.rows.find(row=>row.proposal===receipt.row.proposal)
  // Start from the first page after a write. The original cursor predates the
  // decision, and a newly sorted queue can place the same proposal elsewhere.
  const seeking=!!receipt&&!match&&(!!page.cursor||page.busy)
  useEffect(()=>{
    if(seeking&&!page.busy&&!page.failure)void page.more()
  },[seeking,page.busy,page.failure,page.more,page.cursor])
  const inconsistent=page.rows.some(row=>row.revision!==page.rows[0].revision)||
    new Set(page.rows.map(row=>row.item)).size!==page.rows.length
  const mismatch=!!receipt&&(!match||match.status==='pending'||identity.some(key=>receipt.row[key]!==match[key]))
  const blocked=!!sending||page.busy||seeking||!!failure||inconsistent||!!page.failure||mismatch

  async function decide(row:Candidate,action:Action){
    const write=management.reviewDecide
    if(!write||blocked||active.current||management.grant.aborted||!row.writable||
      row.status!=='pending'||!page.rows.includes(row)||receipt?.row.proposal===row.proposal)return
    const request=new AbortController()
    active.current=request
    setSending(row.proposal)
    remember(undefined)
    const current=()=>!request.signal.aborted&&!management.grant.aborted
    try{
      const result=await write({workspace,release,revision:row.revision,decision:row.proposal+':'+action},request.signal)
      if(!current())return
      if(typeof result.job_id!=='string'||!/^[0-9a-f]{64}$/.test(result.job_id))throw new ServiceError('BAD_FRAME')
      remember({row,action,job:result.job_id})
      refresh(n=>n+1)
    }catch(error){
      if(current())fail(error instanceof ServiceError?error.code:'UNAVAILABLE')
    }finally{
      active.current=undefined
      if(current())setSending('')
    }
  }
  function reload(){fail(undefined);refresh(n=>n+1)}
  if(failure==='FORBIDDEN'||failure==='UNAUTHORIZED')return <Feedback code={failure}/>
  if(page.failure)return <Feedback code={page.failure} retry={reload}/>
  if(inconsistent)return <Feedback code="BAD_FRAME"/>
  return <section className="aux" aria-label="审核队列">
    <div className="workspace-line">
      <h2><ClipboardCheck aria-hidden="true" size={18}/> 审核队列</h2>
      <button onClick={reload} disabled={!!sending||page.busy||seeking}>
        <RefreshCw aria-hidden="true" size={16}/>{failure||receipt?'重新核对':'刷新队列'}
      </button>
    </div>
    <p>发布 · {release}{page.rows.length>0&&' · 修订 '+page.rows[0].revision}</p>
    {!management.reviewDecide&&<Notice>只读 · 未获裁定授权</Notice>}
    {failure&&(failure==='STALE_PARENT'
      ?<Notice tone="error">裁定冲突，重新核对后再操作。</Notice>
      :<><Feedback code={failure}/><Notice>未收到有效回执，请重新核对队列。</Notice></>)}
    {receipt&&<div className="aux-card">
      <DiffPages type="context" label="重建任务" text={'重建任务 · '+receipt.job}/>
      {seeking?<Notice>正在核对原提议…</Notice>:<Result receipt={receipt} match={match}/>}
    </div>}
    {!seeking&&page.busy&&<Notice>读取审核队列…</Notice>}
    {!page.busy&&!page.rows.length&&<Notice>暂无审核项</Notice>}
    {page.rows.map(row=>{
      const writable=row.writable&&management.reviewDecide&&row.status==='pending'&&
        receipt?.row.proposal!==row.proposal
      return <article key={row.proposal} className="aux-card" aria-label={'候选 · '+row.item+' · '+states[row.status].text}>
        <div className="workspace-line">
          <DiffPages type="context" label="候选" text={'候选 · '+row.item}/>
          <AIDiffReview {...states[row.status]}/>
        </div>
        <DiffPages type="before" label="片段" text={'片段 · '+row.fragment}/>
        <DiffPages type="review" label="主张" text={'主张 · '+row.claim}/>
        <details>
          <summary>提议详情</summary>
          <p>提议 · {row.proposal}</p>
          <DiffPages type="context" label="任务" text={'任务 · '+row.task}/>
        </details>
        {writable?<ReviewActions allowed={['confirm','reject']} disabled={blocked}
          onDecision={action=>{if(action!=='withdraw')void decide(row,action)}}/>:<span>只读</span>}
        {sending===row.proposal&&<Notice>正在提交裁定…</Notice>}
      </article>
    })}
    {page.cursor&&!seeking&&<button disabled={blocked} onClick={page.more}>
      <ChevronDown aria-hidden="true"/>更多审核项
    </button>}
  </section>
}

export function NativeReview({context,management}:{context:Release;management:Management}){
  const revoked=useRevoked(management.grant)
  const [binding,bind]=useState({management,epoch:0})
  if(binding.management!==management){
    bind({management,epoch:binding.epoch+1})
    return null
  }
  if(revoked||management.workspace!==context.workspace)return <Feedback code="FORBIDDEN"/>
  if(!management.reviewQueue)return <Notice>未获审核队列授权。</Notice>
  return <Queue key={JSON.stringify([context.workspace,context.release,binding.epoch])}
    context={context} management={management} read={management.reviewQueue}/>
}
