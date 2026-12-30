import {Button as UiButton} from '../../components/ui/Button'
import {Disclosure} from '../../components/ui/Disclosure'
import {useEffect,useLayoutEffect,useRef,useState} from 'react'
import {ChevronDown,ClipboardCheck,RefreshCw,Send,X} from 'lucide-react'
import {ServiceError,type ErrorCode,type Release} from '../../api/contracts'
import type {Management} from '../../api/repositoryManagement'
import {reviewCandidate,type ReviewCandidate as Candidate,type ReviewScope} from '../../api/publication'
import AIDiffReview,{DiffPages,ReviewActions,ReviewHunk,type DiffLine} from '../../components/kokonutui/ai-diff-review'
import {Notice} from '../../ui/Controls'
import {Feedback} from '../../ui/feedback/Feedback'
import {useRevoked} from '../honey/grant'
import {useWindow} from '../useWindow'
import {NativeHistory} from './NativeHistory'

const states={
  pending:{text:'待审',type:'review'},
  confirmed:{text:'已确认',type:'context'},
  rejected:{text:'已否决',type:'rejected'},
  withdrawn:{text:'已撤回',type:'context'},
  conflict:{text:'裁定冲突',type:'change'},
} as const satisfies Record<string,DiffLine>
const identity=['proposal','revision','fragment','claim','item','task','withdrawal'] as const
const labels={confirm:'确认',reject:'否决',withdraw:'撤回决定'} as const
const outcomes={confirm:'confirmed',reject:'rejected',withdraw:'withdrawn'} as const
type Action=keyof typeof labels
type Draft={row:Omit<Candidate,'scopes'>;action:Action;snapshot?:string;object?:string;expectedJob?:string}
type Receipt=Draft&{job:string}
type QueueRead=NonNullable<Management['reviewQueue']>

type Group={key:string;members:Candidate[];scope?:ReviewScope}
function groupRows(context:Release,rows:readonly Candidate[],complete:boolean){
  const last=rows.at(-1)
  if(rows.some(row=>row.scopes&&(!complete||row!==last)))return
  const scopes=new Map(last?.scopes?.map(scope=>[scope.proposal,scope] as const))
  const groups=new Map<string,Group>()
  let matched=0
  for(const row of rows){
    const scope=scopes.get(row.proposal)
    const preview=scope?.detail?.preview
    if(preview&&preview.withdraw?.object!==row.withdrawal)return
    if(scope?.history.some(entry=>entry.args[2]!==row.claim||entry.args[5]!==row.fragment))return
    // A revision alone is not a snapshot. Keep unbound proposals separate.
    const key=scope?JSON.stringify([context.workspace,context.release,row.revision,
      scope.snapshot,row.fragment,row.claim]):row.proposal
    if(scope)matched++
    const group=groups.get(key)
    if(!group)groups.set(key,{key,scope,members:[row]})
    else{
      const head=group.scope
      if(!head||!scope||head.certificate!==scope.certificate||head.covered!==scope.covered||
        head.applicable!==scope.applicable||head.r69!==scope.r69)return
      group.members.push(row)
    }
  }
  if(scopes.size!==matched)return
  return {groups:[...groups.values()],scopes}
}

function FrozenGroup({scope,members}:{scope:ReviewScope;members:Candidate[]}){
  const [first]=members
  const count=(status:Candidate['status'])=>members.filter(row=>row.status===status).length
  return <header>
    <h3>快照 {scope.snapshot} · {members.length} 项</h3>
    <DiffPages type="before" label="片段" text={'片段 · '+first.fragment}/>
    <DiffPages type="review" label="主张" text={'主张 · '+first.claim}/>
    <p>待审 {count('pending')} · 已确认 {count('confirmed')} · 已否决 {count('rejected')} · 裁定冲突 {count('conflict')}
      {count('withdrawn')>0&&' · 已撤回 '+count('withdrawn')}</p>
    {scope.applicable===false&&<Notice>已失效 · 文档不适用于此快照</Notice>}
    {scope.applicable===null&&<Notice>文档适用范围待核对</Notice>}
    {!scope.covered?<Notice>冻结成员未全部核验</Notice>:scope.certificate
      ?<DiffPages type="context" label="完整性证书" text={'完整性证书 · '+scope.certificate}/>
      :<Notice>完整性证书缺失或未核验</Notice>}
    {scope.r69&&scope.covered&&scope.certificate&&scope.applicable===true&&members.length>0&&
      members.every(row=>row.status==='rejected')&&<p>发布记录 · R69 全部排除</p>}
  </header>
}

function Result({receipt,match}:{receipt:Receipt;match?:Candidate}){
  if(!match||identity.some(key=>receipt.row[key]!==match[key]))
    return <Notice tone="error">未能核对原提议。</Notice>
  if(match.status==='pending')return <Notice>任务已受理，裁定待核对。</Notice>
  if(match.status!==outcomes[receipt.action])
    return <Notice tone="error">裁定冲突，请核对当前审核状态。</Notice>
  return <p role="status" className="tri-review-receipt">队列已核对 · 候选 {match.item} · {states[match.status].text}</p>
}

// A draft is window-local. Never copy excerpts or another proposal's
// projections into a draft, a receipt, browser storage or the write request.
function draftFor(row:Candidate,action:Action,scope?:ReviewScope):Draft{
  const {scopes:_,...target}=row
  const preview=scope?.detail?.preview?.[action]
  return {row:target,action,snapshot:scope?.snapshot,object:preview?.object,expectedJob:preview?.job}
}
function unchanged(draft:Draft,row:Candidate,scope?:ReviewScope){
  return identity.every(k=>row[k]===draft.row[k])&&row.writable&&row.status==='pending'&&
    scope?.applicable!==false&&scope?.snapshot===draft.snapshot&&
    (draft.action==='withdraw')===(row.withdrawal!==undefined)&&
    (draft.action!=='withdraw'||!!draft.object&&draft.object===row.withdrawal)&&
    scope?.detail?.preview?.[draft.action]?.job===draft.expectedJob&&
    scope?.detail?.preview?.[draft.action]?.object===draft.object
}

async function recheck(context:Release,read:QueueRead,draft:Draft,expected:ReviewScope|undefined,
  signal:AbortSignal,grant:AbortSignal){
  const rows:Candidate[]=[]
  let cursor:string|null=null
  const visited=new Set<string>()
  const seen=new Set<string>()
  const {workspace,release}=context
  do{
    const response:Awaited<ReturnType<QueueRead>>=await read(cursor===null?{workspace,release}:{workspace,release,cursor},signal)
    if(signal.aborted||grant.aborted)throw new ServiceError('CANCELLED')
    if(response.release!==release)throw new ServiceError('STALE_PARENT')
    for(const raw of response.candidates){
      const row=reviewCandidate(raw)
      if(seen.has(row.proposal)||row.revision!==draft.row.revision)throw new ServiceError('STALE_PARENT')
      rows.push(row)
      seen.add(row.proposal)
    }
    cursor=response.next_cursor
    if(cursor!==null){
      if(!cursor||visited.has(cursor)||!response.candidates.length)throw new ServiceError('BAD_CURSOR')
      visited.add(cursor)
    }
  }while(cursor!==null)
  const projection=groupRows(context,rows,true)
  if(!projection)throw new ServiceError('BAD_FRAME')
  const current=rows.find(row=>row.proposal===draft.row.proposal)
  const scope=projection.scopes.get(draft.row.proposal)
  if(!current||!unchanged(draft,current,scope)||JSON.stringify(expected)!==JSON.stringify(scope))
    throw new ServiceError('STALE_PARENT')
}

function Queue({context,management,read}:{context:Release;management:Management;read:QueueRead}){
  const {workspace,release}=context
  const [attempt,refresh]=useState(0)
  const [sending,setSending]=useState('')
  const [failure,fail]=useState<ErrorCode>()
  const [receipt,remember]=useState<Receipt>()
  const [draft,stage]=useState<Draft>()
  const editor=useRef<HTMLElement>(null)
  const previousFocus=useRef<HTMLElement|null>(null)
  useLayoutEffect(()=>{
    if(draft)editor.current?.focus()
    else if(previousFocus.current){
      if(previousFocus.current.isConnected)previousFocus.current.focus()
      previousFocus.current=null
    }
  },[draft])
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
  const seeking=!!(receipt||draft)&&(!!page.cursor||page.busy)
  useEffect(()=>{
    if(seeking&&!page.busy&&!page.failure)void page.more()
  },[seeking,page.busy,page.failure,page.more,page.cursor])
  const projection=groupRows(context,page.rows,!page.cursor&&!page.busy)
  const inconsistent=!projection||page.rows.some(row=>row.revision!==page.rows[0].revision)||
    new Set(page.rows.map(row=>row.item)).size!==page.rows.length
  const mismatch=!!receipt&&(!match||match.status==='pending'||identity.some(key=>receipt.row[key]!==match[key])||
    !!receipt.snapshot&&projection?.scopes.get(receipt.row.proposal)?.snapshot!==receipt.snapshot)
  const blocked=!!sending||page.busy||seeking||!!failure||inconsistent||!!page.failure||mismatch

  const pending=draft&&page.rows.find(row=>row.proposal===draft.row.proposal)
  const selection=draft&&projection?.scopes.get(draft.row.proposal)
  const ready=!!draft&&!!pending&&unchanged(draft,pending,selection)
  async function decide(){
    const write=management.reviewDecide
    if(!draft||!ready||!write||blocked||active.current||management.grant.aborted||page.cursor)return
    const {row,action}=draft
    const request=new AbortController()
    active.current=request
    setSending(row.proposal)
    remember(undefined)
    const current=()=>!request.signal.aborted&&!management.grant.aborted
    try{
      await recheck(context,read,draft,selection,request.signal,management.grant)
      if(!current())return
      const result=await write({workspace,release,revision:row.revision,decision:row.proposal+':'+action},request.signal)
      if(!current())return
      if(typeof result.job_id!=='string'||!/^[0-9a-f]{64}$/.test(result.job_id))throw new ServiceError('BAD_FRAME')
      const expected=selection?.detail?.preview?.[action]
      if((action==='withdraw'&&!expected)||expected&&expected.job!==result.job_id)throw new ServiceError('BAD_FRAME')
      previousFocus.current=null
      remember({...draft,job:result.job_id})
      stage(undefined)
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
  if(inconsistent||!projection)return <Feedback code="BAD_FRAME"/>
  return <section className="aux" aria-label="审核队列">
    <div className="workspace-line">
      <h2><ClipboardCheck aria-hidden="true" size={18}/> 审核队列</h2>
      <UiButton onClick={reload} disabled={!!sending||page.busy||seeking}>
        <RefreshCw aria-hidden="true" size={16}/>{failure||receipt||draft?'重新核对':'刷新队列'}
      </UiButton>
    </div>
    <p>发布 · {release}{page.rows.length>0&&' · 修订 '+page.rows[0].revision}</p>
    {!management.reviewDecide&&<Notice>只读 · 未获裁定授权</Notice>}
    {failure&&(failure==='STALE_PARENT'
      ?<Notice tone="error">裁定冲突，重新核对后再操作。</Notice>
      :<><Feedback code={failure}/><Notice>未收到有效回执，请重新核对队列。</Notice></>)}
    {receipt&&<div className="aux-card">
      <DiffPages type="context" label="重建任务" text={'重建任务 · '+receipt.job}/>
      {receipt.object&&(receipt.action==='withdraw'
        ?<DiffPages type="context" label="原决定快照" text={'原决定快照 · '+receipt.object}/>
        :<DiffPages type="context" label="决定对象" text={'决定对象 · '+receipt.object}/>)}
      {seeking?<Notice>正在核对原提议…</Notice>:<Result receipt={receipt} match={mismatch&&match?.status!=='pending'?undefined:match}/>}
    </div>}
    {draft&&<section className="aux-card" aria-label="裁定草稿" ref={editor} tabIndex={-1}>
      <h3>裁定草稿 · {labels[draft.action]} · 候选 {draft.row.item}</h3>
      <p>发布 {release} · 修订 {draft.row.revision}{draft.snapshot&&' · 快照 '+draft.snapshot}</p>
      <DiffPages type="context" label="原提议" text={'原提议 · '+draft.row.proposal}/>
      {draft.object&&(draft.action==='withdraw'
        ?<DiffPages type="review" label="拟撤回快照" text={'拟撤回快照 · '+draft.object}/>
        :<DiffPages type="review" label="拟提交决定" text={'拟提交决定 · '+draft.object}/>)}
      {seeking?<Notice>正在核对队列…</Notice>:!ready?
        <Notice tone="error">{pending?'当前状态 · '+states[pending.status].text+' · 裁定条件已变化':'当前队列未找到原提议'}</Notice>:
        selection?.detail&&<ReviewHunk original={selection.detail.original} proposal={selection.detail.proposed}/>}
      <div className="aux-line">
        <UiButton disabled={blocked||!ready||!!page.cursor} onClick={decide}><Send size={16} aria-hidden="true"/>提交裁定</UiButton>
        <UiButton disabled={!!sending} onClick={()=>stage(undefined)}><X size={16} aria-hidden="true"/>放弃草稿</UiButton>
      </div>
    </section>}
    {!seeking&&page.busy&&<Notice>读取审核队列…</Notice>}
    {!page.busy&&!page.rows.length&&<Notice>暂无审核项</Notice>}
    {page.cursor&&<Notice>已载入 {page.rows.length} 项 · 冻结范围待读完队列后核对</Notice>}
    {projection.groups.map(({key,scope,members})=><section key={key} className="aux">
      {scope&&<FrozenGroup scope={scope} members={members}/>}
      {members.map(row=>{
      const binding=projection.scopes.get(row.proposal)
      const withdrawal=row.withdrawal!==undefined
      const writable=scope?.applicable!==false&&row.writable&&management.reviewDecide&&row.status==='pending'&&
        (!withdrawal||binding?.detail?.preview?.withdraw?.object===row.withdrawal)&&
        receipt?.row.proposal!==row.proposal
      return <article key={row.proposal} className="aux-card" aria-label={'候选 · '+row.item+' · '+states[row.status].text}>
        <div className="workspace-line">
          <DiffPages type="context" label="候选" text={'候选 · '+row.item}/>
          <AIDiffReview {...states[row.status]}/>
        </div>
        {!scope&&<>
          {!page.cursor&&<p>快照未核验</p>}
          <DiffPages type="before" label="片段" text={'片段 · '+row.fragment}/>
          <DiffPages type="review" label="主张" text={'主张 · '+row.claim}/>
        </>}
        {binding?.r68&&<p>发布记录 · R68 已否决</p>}
        {withdrawal&&<DiffPages type="context" label="原决定快照" text={'原决定快照 · '+row.withdrawal}/>}
        {binding&&<NativeHistory release={release} records={binding.history}/>}
        {binding?.detail?<ReviewHunk original={binding.detail.original} proposal={binding.detail.proposed}/>:
          !page.cursor&&<p>原文对照不可用</p>}
        <Disclosure label="提议详情">
          <p>提议 · {row.proposal}</p>
          <DiffPages type="context" label="任务" text={'任务 · '+row.task}/>
        </Disclosure>
        {writable?<ReviewActions allowed={withdrawal?['withdraw']:['confirm','reject']} disabled={blocked||!!draft||!!page.cursor}
          onDecision={action=>{
            if((action==='withdraw')!==withdrawal||draft||blocked||page.cursor)return
            previousFocus.current=document.activeElement instanceof HTMLElement?document.activeElement:null
            stage(draftFor(row,action,binding))
          }}/>:<span>只读</span>}
        {sending===row.proposal&&<Notice>正在复核并提交裁定…</Notice>}
      </article>
      })}
    </section>)}
    {page.cursor&&!seeking&&<UiButton disabled={blocked} onClick={page.more}>
      <ChevronDown aria-hidden="true"/>更多审核项
    </UiButton>}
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
