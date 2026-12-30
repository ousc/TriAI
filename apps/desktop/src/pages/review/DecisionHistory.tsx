import {Button as UiButton} from '../../components/ui/Button'
import {Disclosure} from '../../components/ui/Disclosure'
import {useEffect,useRef,useState} from 'react'
import type { Release, Service } from '../../api/contracts'
import { Notice } from '../../ui/Controls'

export type Citation = Release & {
  revision:string; fragment:string; quote:string; honey_id:string
  // The original R80 arguments are independent of the display text.
  r80?:readonly [string,string,string,string,string,string,string]
}
export type HistoryEntry = {
  sequence:string; event:'proposal'|'review'|'replacement'|'reconsideration'
  decision:string; reason:string; discarded:string[]; counter:string[]
  conflict:boolean; invalidAssumption?:string; citations:Citation[]
}
const events = {proposal:'提议', review:'审核',replacement:'替代',reconsideration:'复议'}
export function DecisionHistory({context,entries,locate,service}:{
  context:Release;entries:readonly HistoryEntry[];locate:(citation:Citation)=>void;service?:Service
}) {
  const current=useRef<AbortController|null>(null)
  const [failure,setFailure]=useState(false)
  useEffect(()=>{
    setFailure(false)
    return ()=>{current.current?.abort();current.current=null}
  },[context.workspace,context.release,service,entries])
  async function open(c:Citation){
    if(!service){locate(c);return}
    current.current?.abort()
    const controller=new AbortController()
    current.current=controller
    setFailure(false)
    try{
      const reply=await service.call('explain',{workspace:c.workspace,release:c.release,
        view:'summary',subject:{honey_id:c.honey_id}},controller.signal)
      if(controller.signal.aborted)return
      const r=reply.result
      const expected=c.r80
      if(reply.workspace!==c.workspace||reply.release!==c.release||r.view!=='summary'||!r.member||
        r.honey_id!==c.honey_id||r.relation!=='R80'||r.args.length!==7||r.args[5]!==c.fragment||
        !expected||!r.args.every((value,i)=>value===expected[i])){
        setFailure(true)
        return
      }
      locate(c)
    }catch{
      if(!controller.signal.aborted)setFailure(true)
    }
  }
  if (!entries.length) return <small>暂无决定</small>
  const ordered = [...entries].sort((a,b)=>a.sequence.length-b.sequence.length || a.sequence.localeCompare(b.sequence))
  return <Disclosure label={<>决定历史 · {entries.length}</>}>
    {ordered.some(e=>e.conflict) && <Notice>设计理由冲突</Notice>}
    {failure && <Notice tone="error">原版引文核对失败，请重选</Notice>}
    <ol>{ordered.map(entry=><li key={entry.sequence}>
      <strong>修订 {entry.sequence} · {events[entry.event]}{entry.decision!==events[entry.event] && ' · '+entry.decision}</strong>
      {entry.invalidAssumption && <Notice>待复议 · 假设失效 · {entry.invalidAssumption}</Notice>}
      <dl>
        <dt>{entry.conflict?'争议理由':'理由'}</dt><dd>{entry.reason}</dd>
        {entry.discarded.length>0 && <><dt>未采纳方案</dt><dd>{entry.discarded.join('、')}</dd></>}
        {entry.counter.length>0 && <><dt>反证</dt><dd>{entry.counter.join('、')}</dd></>}
      </dl>
      {entry.citations.map((c,i)=>c.workspace===context.workspace && c.release && c.revision && c.fragment && c.quote && c.honey_id &&
        <UiButton key={i} onClick={()=>void open(c)}>查看引文 · {c.revision} · 片段 {c.fragment} · {c.quote}</UiButton>)}
    </li>)}</ol>
  </Disclosure>
}
