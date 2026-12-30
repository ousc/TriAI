import {Button as UiButton} from '../../components/ui/Button'
import { useLayoutEffect, useRef, useState } from 'react'
import type { Release } from '../../api/contracts'
import { Notice } from '../../ui/Controls'
import { same } from '../pinned'
import { useRevoked } from './grant'
import { Download,RotateCcw,X } from 'lucide-react'

type Action = 'export'|'replay'
export type Binding = Release & {
  honey_id:string; rule_version:string; relation:string; args:readonly string[]; member:boolean
}
export type Report = Binding & {
  blocks:number; integrity:'complete'|'missing'|'corrupt'; differences:readonly string[]
  recomputed?:boolean; comparedToRelease?:boolean; tables?:readonly string[]
}
// Only an authorized host can supply a report. Ordered progress alone never
// authenticates the archive or establishes agreement with a trusted release.
export type ReplayHost = Partial<Record<Action,
  (binding:Binding,part:(index:number)=>void,signal:AbortSignal)=>Promise<Report>>> & {grant?:AbortSignal}
type Props = {binding:Binding;tables:readonly string[];host:ReplayHost}
const answer=(value:boolean)=>value?'成立':'不成立'
function equalStrings(a:readonly string[],b:readonly string[]) {
  return Array.isArray(b) && a.length===b.length && a.every((value,index)=>value===b[index])
}
function validReport(binding:Binding,tables:readonly string[],r:Report) {
  return same(binding,r) && binding.honey_id===r.honey_id && binding.rule_version===r.rule_version &&
    binding.relation===r.relation && equalStrings(binding.args,r.args) && binding.member===r.member &&
    Number.isSafeInteger(r.blocks) && r.blocks>=0 && ['complete','missing','corrupt'].includes(r.integrity) &&
    Array.isArray(r.differences) && Array.from(r.differences).every(v=>typeof v==='string' && v.trim()) &&
    (r.recomputed===undefined || typeof r.recomputed==='boolean') &&
    (r.comparedToRelease===undefined || typeof r.comparedToRelease==='boolean') &&
    (r.tables===undefined || equalStrings(tables,r.tables))
}

function Session({binding,tables,host}:Props) {
  const {grant}=host
  const revoked=useRevoked(grant)
  const active=useRef<AbortController|null>(null)
  const [count,setCount]=useState<number>()
  const [status,setStatus]=useState('')
  const [report,setReport]=useState<Report>()
  useLayoutEffect(()=>{
    const abort=()=>{
      const job=active.current
      active.current=null
      job?.abort()
    }
    setReport(undefined);setStatus('');setCount(undefined)
    grant?.addEventListener('abort',abort)
    return ()=>{grant?.removeEventListener('abort',abort);abort()}
  },[host,host.replay,host.export,grant,revoked])

  function cancel() {
    const job=active.current
    active.current=null
    job?.abort()
    setCount(undefined)
    setReport(undefined)
    setStatus('已取消')
  }
  async function start(action:Action) {
    const run=host[action]
    if (!run || active.current || grant?.aborted) return
    const controller=new AbortController()
    active.current=controller
    const current=()=>active.current===controller && !controller.signal.aborted && !grant?.aborted
    let next=0, ordered=true
    setCount(0);setStatus('');setReport(undefined)
    try {
      if (binding.rule_version!=='triai/1' || typeof binding.member!=='boolean' ||
          ![binding.workspace,binding.release,binding.honey_id,binding.relation].every(v=>typeof v==='string' && v.trim()) ||
          !binding.args.every(v=>typeof v==='string' && /^(0|[1-9][0-9]*)$/.test(v))) throw Error()
      const result=await run({...binding,args:[...binding.args]},index=>{
        if (!current()) return
        if (index!==next) ordered=false
        setCount(++next)
      },controller.signal)
      if (!current()) return
      if (!validReport(binding,tables,result)) throw Error()
      const incomplete=!ordered || next===0 || next!==result.blocks || result.integrity==='missing'
      const integrity=incomplete?'missing':result.integrity
      const recomputed=action==='replay' && integrity==='complete' ? result.recomputed : undefined
      setReport({...binding,blocks:result.blocks,integrity,recomputed,differences:[...result.differences]})
      if (incomplete) setStatus('归档缺块或乱序')
      else if (integrity!=='complete') setStatus('归档损坏')
      else if (result.differences.length) setStatus('与原记录不符')
      else if (action==='export') setStatus('归档已导出')
      else if (recomputed===undefined) setStatus('未完成复算')
      else if (recomputed!==binding.member) setStatus('复算不符')
      else if (result.comparedToRelease!==true) setStatus('包内复算一致，未比对可信发布')
      else if (tables.length && !result.tables) setStatus('未核对读取表')
      else setStatus('复算与发布一致')
    } catch(error) {
      if (current()) {
        setReport(undefined)
        const code=error instanceof Error?error.message:''
        setStatus(code==='CANCELLED'?'已取消':code==='EXISTS'?'文件已存在，请选择新文件':
          code==='INCOMPLETE'?'归档缺块或乱序':code==='BAD_SOURCE'?'归档损坏或不可读':
          code==='REPLAY_MISMATCH'?'与原记录不符':code==='BUSY'?'已有文件操作进行中':
          code==='FORBIDDEN'?'未获授权':action==='export'?'导出失败':'回放失败')
      }
    } finally {
      if (active.current===controller) {active.current=null;setCount(undefined)}
    }
  }
  if (revoked) return <Notice tone="error">授权已撤销，已停止导出与回放</Notice>
  return <div className="aux-card">
    <h2>导出与回放</h2>
    <p>规则 {binding.rule_version} · 读取表 {tables.join('、') || '无'}</p>
    <div className="aux-line">
      {host.export && <UiButton disabled={count!==undefined} onClick={()=>void start('export')}><Download aria-hidden/>导出蜜</UiButton>}
      {host.replay && <UiButton disabled={count!==undefined} onClick={()=>void start('replay')}><RotateCcw aria-hidden/>离线回放</UiButton>}
      {!host.export && !host.replay && <small>仅限摘要</small>}
      {count!==undefined && <>已接收 {count} 块<UiButton onClick={cancel}><X aria-hidden/>取消</UiButton></>}
    </div>
    <p role="status">{status}</p>
    {report && <div>
      <p>归档 · {{complete:'完整',missing:'缺块',corrupt:'损坏'}[report.integrity]} · 预计 {report.blocks} 块</p>
      <p>原记录 · {answer(binding.member)}{report.recomputed!==undefined && ' · 复算 · '+answer(report.recomputed)}</p>
      {report.differences.map((difference,i)=><p key={i}>{difference}</p>)}
    </div>}
  </div>
}
export function ReplayPanel(props:Props) {
  // A new version, relation or read set must never inherit a prior report.
  return <Session key={JSON.stringify([props.binding,props.tables])} {...props}/>
}
