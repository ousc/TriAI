import {Button as UiButton} from '../../components/ui/Button'
import type { Release } from '../../api/contracts'
import { navigate } from '../../navigation/routes'
import { EventTimeline, type TimedEvent } from './EventTimeline'
export { DispatchInspector } from './DispatchInspector'

export type Hop = {
  name:string; location:string; repository:string; commit:string; target:string
  implementations:readonly {declaration:string; location:string}[]
  protocol?:{source:string; destination:string; condition:string}
  events:readonly TimedEvent[]
}
export function CallInspector({context,hop,honey}: {context:Release; hop:Hop; honey:string}) {
  return <aside aria-label="调用详情" className="repository-row">
    <h2>{hop.name}</h2>
    <p>{hop.repository} · {hop.commit} · 构建目标 {hop.target}</p>
    <code>{hop.location}</code>
    {!!hop.implementations.length && <>
      <h3>派发候选</h3>
      <ul>{hop.implementations.map(item => <li key={JSON.stringify(item)}>{item.declaration} · {item.location}</li>)}</ul>
    </>}
    {hop.protocol && <>
      <h3>候选协议路径</h3>
      <p>{hop.protocol.source} → {hop.protocol.destination}</p>
      <p>{hop.protocol.condition}</p>
    </>}
    {!hop.events.length && <p>暂无运行事件</p>}
    <UiButton onClick={() => navigate({page:'honey',context,selection:honey})}>查看调用蜜</UiButton>
    <EventTimeline events={hop.events} context={context}/>
  </aside>
}
