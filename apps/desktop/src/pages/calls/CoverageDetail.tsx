import {Button as UiButton} from '../../components/ui/Button'
import { Notice } from '../../ui/Controls'
import type {Capture,ParentGroup} from '../../api/traceTimeline'

const states={'0':'完整覆盖，未发生','1':'已观测','2':'覆盖不足'}

export function CaptureWindows({capture}:{capture:Capture}){
  return <section className="coverage-detail">
    <h3>运行覆盖 · 批次 {capture.run}</h3>
    <p>部署 {capture.deployment} · 代次 {capture.generation}</p>
    <ul>{capture.windows.map(w=><li key={JSON.stringify([w.snapshot,w.scope,w.key])}>
      快照 {w.snapshot} · 范围 {w.scope} · 事件类别 {w.key} · <strong>{states[w.state]}</strong>
    </li>)}</ul>
  </section>
}

export type Coverage = {
  state?:'0'|'1'|'2'
  parents?:readonly ParentGroup[]
  deployment:string; generation:string; attempt:string; groups:readonly string[]
  // The service supplies R81/R82, never inferred from endpoint proximity.
  chain:{kind:'observed'|'gap'; send:string; write:string} | {kind:'unknown'}
}

export function CoverageDetail({report,locate}: {report:Coverage; locate:(id:string)=>void}) {
  const {chain} = report
  return <div className="coverage-detail">
    <h3>{report.state===undefined?'运行端点':'采集 · '+states[report.state]}</h3>
    <p>部署 {report.deployment} · 代次 {report.generation} · 尝试 {report.attempt}</p>
    {report.parents?.length?<ul>{report.parents.map(p=><li key={p.group}>
      父组 {p.group} · {p.closed?'已封闭':'未封闭'} · {p.inputs===0?'缺少输入记录':
        p.missing>0?'缺少同批次父事件的输入 '+p.missing+' / '+p.inputs:
          p.closed?'联合输入完整 · '+p.inputs:'已关联输入 '+p.inputs}
    </li>)}</ul>:<p>父组 · {report.groups.join('、') || '未提供'}</p>}
    {chain.kind === 'unknown' ? <Notice>端点或关联依据不足</Notice> :
      <div className="workspace-line">
        <strong>{chain.kind === 'observed' ? '链路已观测' : '双端已观测，链路缺失'}</strong>
        <UiButton onClick={() => locate(chain.send)}>定位发送</UiButton>
        <UiButton onClick={() => locate(chain.write)}>定位写入</UiButton>
      </div>}
  </div>
}
