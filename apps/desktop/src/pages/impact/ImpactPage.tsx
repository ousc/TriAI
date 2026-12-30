import {Button as UiButton} from '../../components/ui/Button'
import {Disclosure} from '../../components/ui/Disclosure'
import { useState } from 'react'
import { ServiceError, type Inputs, type Outputs, type Release } from '../../api/contracts'
import { navigate } from '../../navigation/routes'
import { Field, Notice } from '../../ui/Controls'
import { useWindow } from '../useWindow'
import { MigrationTable, type Migration } from './MigrationTable'

const kinds = {direct:'直接影响',potential:'潜在消费者',review:'待复核'}
export type ImpactReason = Outputs['impact']['items'][number] & {
  repository:string; module:string; location:string; kind:keyof typeof kinds
  reason:string; migration?:Migration
}
export type ImpactHost = {
  changes(context:Release):readonly string[]
  read(input:Inputs['impact'],signal:AbortSignal):Promise<Omit<Outputs['impact'],'items'> & {items:ImpactReason[]}>
}
function affectedKey(item:ImpactReason) {
  return JSON.stringify([item.repository,item.module,item.old_use])
}

function Uses({context,host,change}:{context:Release;host:ImpactHost;change:string}) {
  const page = useWindow<ImpactReason>([context.workspace,context.release,change],async (cursor,signal) => {
    const result = await host.read({...context,change,...(cursor === undefined ? {} : {cursor})},signal)
    if (result.workspace !== context.workspace || result.release !== context.release) throw new ServiceError('BAD_FRAME')
    return result
  },item=>JSON.stringify([affectedKey(item),item.kind,item.honey_id,item.reason]))
  const uses = new Map<string,ImpactReason[]>()
  for (const item of page.rows) {
    const key = affectedKey(item)
    const group = uses.get(key) ?? []
    group.push(item)
    uses.set(key,group)
  }
  const modules = new Map<string,ImpactReason[][]>()
  for (const reasons of uses.values()) {
    const key = JSON.stringify([reasons[0].repository,reasons[0].module])
    const group = modules.get(key) ?? []
    group.push(reasons)
    modules.set(key,group)
  }
  return <div>
    {page.partial && <Notice>影响范围未知</Notice>}
    {(uses.size > 0 || (!page.partial && page.cursor === null)) && <p>使用点 · {(page.partial || page.cursor !== null) && '已载入 '}{uses.size}</p>}
    {[...modules].map(([key,group])=><div key={key} className="repository-row">
      <h2>{group[0][0].repository} / {group[0][0].module} · {group.length}</h2>
      {group.map(reasons => {
        const first = reasons[0]
        const migration = reasons.find(item=>item.migration)?.migration
        return <Disclosure key={first.old_use} label={<>{first.location} · 原因 {reasons.length}</>}>
          {reasons.map(item => <div className="workspace-line" key={JSON.stringify([item.kind,item.honey_id,item.reason])}>
            <span>{kinds[item.kind]} · {item.reason}</span>
            <UiButton onClick={()=>navigate({page:'honey',context,selection:item.honey_id})}>查看蜜</UiButton>
          </div>)}
          {migration && <MigrationTable migration={migration} context={context}/>}
        </Disclosure>
      })}
    </div>)}
    {page.error && <Notice tone="error">{page.error}</Notice>}
    {page.busy ? <><Notice>正在读取使用点…</Notice><UiButton onClick={page.cancel}>取消</UiButton></> :
      page.cursor !== null && (!page.failure || page.action) && <UiButton onClick={page.more}>{page.action ?? '更多使用点'}</UiButton>}
  </div>
}

export function ImpactPage({context,host,selection}:{context:Release;host:ImpactHost;selection?:string}) {
  const changes = host.changes(context)
  const [change,setChange] = useState(selection ?? changes[0] ?? '')
  return <div className="workspace-content">
    <Field label="变更集" value={change} onValueChange={nextValue=>setChange(nextValue)}>
      {!changes.includes(change) && <Field.Option value={change}>未选择</Field.Option>}
      {changes.map(item=><Field.Option key={item}>{item}</Field.Option>)}
    </Field>
    {changes.includes(change) ? <Uses key={JSON.stringify([context,change])} context={context} host={host} change={change}/> :
      <Notice>{changes.length?'变更集不可用':'暂无变更集'}</Notice>}
  </div>
}
