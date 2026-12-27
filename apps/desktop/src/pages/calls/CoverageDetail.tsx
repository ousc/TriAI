import { Notice } from '../../ui/Controls'

export type Coverage = {
  state:'0'|'1'|'2'
  deployment:string; generation:string; attempt:string; groups:readonly string[]
  // The service supplies R81/R82, never inferred from endpoint proximity.
  chain:{kind:'observed'|'gap'; send:string; write:string} | {kind:'unknown'}
}

export function CoverageDetail({report,locate}: {report:Coverage; locate:(id:string)=>void}) {
  const {chain} = report
  return <div className="coverage-detail">
    <h3>采集 · {{'0':'完整覆盖，未发生','1':'已观测','2':'覆盖不足'}[report.state]}</h3>
    <p>部署 {report.deployment} · 代次 {report.generation} · 尝试 {report.attempt}</p>
    <p>父组 · {report.groups.join('、') || '未提供'}</p>
    {chain.kind === 'unknown' ? <Notice>端点或关联依据不足</Notice> :
      <div className="workspace-line">
        <strong>{chain.kind === 'observed' ? '链路已观测' : '双端已观测，链路缺失'}</strong>
        <button onClick={() => locate(chain.send)}>定位发送</button>
        <button onClick={() => locate(chain.write)}>定位写入</button>
      </div>}
  </div>
}
