import {Button as UiButton} from '../../components/ui/Button'
import {Disclosure} from '../../components/ui/Disclosure'
import type { Release, Service } from '../../api/contracts'
import { Notice } from '../../ui/Controls'
import { usePinned } from '../pinned'
import { DecisionForm, type Action, type DecisionHost, type DecisionReceipt } from './DecisionForm'
import { DecisionHistory, type Citation, type HistoryEntry } from './DecisionHistory'
import { diffPreview } from '../../components/kokonutui/ai-diff-review'

const states={pending:'待审',confirmed:'已确认',rejected:'已否决',invalid:'已失效'}
type Scope = {snapshot:string;fragment:string;claim:string}
export type Candidate = {
  id:string; task:string; proposal:string; status:keyof typeof states; r68:boolean
  previous?:string; allowed:readonly Action[]; history:HistoryEntry[]
}
export type Group = Scope & {
  title:string; original:string; applicable:boolean; r69:boolean
  certificate?:Scope & {id:string; members:readonly string[]}
  candidates:readonly Candidate[]
}
export type ReviewHost = {
  read:(scope:Release,signal:AbortSignal)=>Promise<Release & {revision:string;groups:readonly Group[]}>
  decisions?:DecisionHost
  service?:Service
  locate:(citation:Citation)=>void
}
function scope(g:Scope) {return JSON.stringify([g.snapshot,g.fragment,g.claim])}
// Keep the original manifest pinned. Only the receipt's release can supply
// the resulting state, even if a newer publication is already available.
function DecisionReadback({receipt,host,group,candidate}:{
  receipt:DecisionReceipt;host:ReviewHost;group:Group;candidate:Candidate
}) {
  const {data,reload}=usePinned(receipt,host.read)
  if(data===undefined)return <Notice>正在核对新发布…</Notice>
  if(!data)return <><Notice tone="error">新发布读取失败</Notice><UiButton onClick={reload}>重新核对</UiButton></>
  const groups=data.groups.filter(g=>scope(g)===scope(group))
  const rows=groups.length===1?groups[0].candidates.filter(c=>c.id===candidate.id):[]
  const item=rows.length===1?rows[0]:undefined
  if(!item||item.task!==candidate.task||item.proposal!==candidate.proposal||
    (item.previous!==receipt.decision&&!item.history.some(h=>h.event!=='proposal'&&h.decision===receipt.decision))){
    return <Notice tone="error">新发布中未能核对该裁定</Notice>
  }
  const conflict=(receipt.action==='confirm'&&item.status!=='confirmed')||
    (receipt.action==='reject'&&item.status!=='rejected')||
    item.history.some(h=>h.decision===receipt.decision&&h.conflict)
  return <div className="aux-card">
    <strong>发布 {data.release} · 候选 {item.id} · {states[item.status]}</strong>
    {conflict&&<Notice tone="error">裁定存在冲突</Notice>}
    <DecisionHistory context={{workspace:data.workspace,release:data.release}}
      entries={item.history} locate={host.locate} service={host.service}/>
  </div>
}
function ReviewGroup({context,revision,group,host,selection}:{
  context:Release;revision:string;group:Group;host:ReviewHost;selection?:string
}) {
  const {candidates,certificate,snapshot,fragment,claim}=group
  const ids = new Set(candidates.map(c=>c.id))
  const complete = certificate && certificate.id && scope(certificate)===scope(group) &&
    certificate.members.length===ids.size && new Set(certificate.members).size===ids.size &&
    certificate.members.every(item=>ids.has(item))
  const excluded = complete && group.applicable && group.r69 && candidates.length>0 &&
    candidates.every(c=>c.r68 && c.task && c.status==='rejected')
  return <article className="aux-card">
    <h2>{group.title}</h2>
    <p>快照 {snapshot} · 片段 {fragment} · 主张 {claim} · {ids.size} 项</p>
    <p>{complete?'完整性证书 '+certificate.id:certificate?.id?'证书范围不符':'完整性证书缺失'}
      {!group.applicable && ' · 文档不适用'}</p>
    {excluded && <Notice>已排除全部候选 · R69</Notice>}
    {!ids.size && <Notice>冻结清单为空</Notice>}
    {candidates.map(c=><Disclosure key={c.id} defaultOpen={selection===c.id} label={<>{states[c.status]} · {c.id} · {diffPreview(c.proposal)}
        {c.r68 && c.status==='rejected' && c.task && ' · R68'}</>}>
      <DecisionForm original={group.original} proposal={c.proposal} host={host.decisions}
        readback={receipt=><DecisionReadback receipt={receipt} host={host} group={group} candidate={c}/>}
        allowed={c.status==='invalid'||!c.task?[]:c.allowed}
        target={{...context,revision,snapshot,fragment,claim,item:c.id,task:c.task,previous:c.previous}}/>
      <DecisionHistory context={context} entries={c.history} locate={host.locate} service={host.service}/>
    </Disclosure>)}
  </article>
}
export function ReviewPage({context,host,selection}:{context:Release;host:ReviewHost;selection?:string}) {
  const {data,reload}=usePinned(context,host.read)
  if (data===false) return <><Notice tone="error">清单加载失败</Notice><UiButton onClick={reload}>重试</UiButton></>
  if (!data) return <Notice>正在加载清单…</Notice>
  if (new Set(data.groups.map(scope)).size!==data.groups.length ||
      data.groups.some(g=>new Set(g.candidates.map(c=>c.id)).size!==g.candidates.length))
    return <Notice tone="error">清单标识重复 · 无法审核</Notice>
  return <div className="aux">
    <p>发布 {context.release} · 审核清单 {data.revision}</p>
    {!data.groups.length && <Notice>暂无审核项</Notice>}
    {selection && !data.groups.some(g=>g.candidates.some(c=>c.id===selection)) && <Notice>清单中无此候选</Notice>}
    {data.groups.map(group=><ReviewGroup key={JSON.stringify([context,scope(group),data.revision])}
      context={context} revision={data.revision} group={group} host={host} selection={selection}/>)}
  </div>
}
