import {Button as UiButton} from '../../components/ui/Button'
import { useEffect, useState } from 'react'
import { ServiceError, type ErrorCode, type Release } from '../../api/contracts'
import { Feedback } from '../../ui/feedback/Feedback'
import { navigate } from '../../navigation/routes'
import { Field, Notice } from '../../ui/Controls'
import { useReadingFilter } from '../reading'
import { DocumentReader, type DocumentFragment } from './DocumentReader'
import './knowledge.css'

type Reference = {id:string; location:string; honey:string} & (
  | {kind:'bound'; declaration:string}
  | {kind:'ambiguous'; candidates:readonly string[]}
  | {kind:'unbound'}
)
export type Declaration = {
  module:string; target:string; declaration:string; signature:string; location:string; honey:string
  references:readonly Reference[]; fragments:readonly DocumentFragment[]
}
export type ReadKnowledge = (context:Release, signal:AbortSignal) => Promise<Release & {
  declarations:readonly Declaration[]; coverage:'complete'|'partial'|'unknown'
}>

// Only target and declaration IDs travel in a link. Overloaded names are labels.
export function symbolKey(symbol:Pick<Declaration,'target'|'declaration'>) {
  return JSON.stringify([symbol.target,symbol.declaration])
}

export function SymbolReader({context,read,selection}: {context:Release; read:ReadKnowledge; selection?:string}) {
  const [module,setModule] = useReadingFilter('knowledge.module','')
  const [target,setTarget] = useReadingFilter('knowledge.target','')
  const [attempt,retry] = useState(0)
  const [data,setData] = useState<Awaited<ReturnType<ReadKnowledge>> | null | ErrorCode | 'error'>(null)
  const {workspace,release} = context
  useEffect(() => {
    const request = new AbortController()
    setData(null)
    async function load() {
      try {
        const result = await read({workspace,release},request.signal)
        if (request.signal.aborted) return
        const keys = new Set(result.declarations.map(symbolKey))
        setData(result.release === release && result.workspace === workspace
          && keys.size === result.declarations.length ? result : 'error')
      } catch(error) {
        if (!request.signal.aborted) setData(error instanceof ServiceError ? error.code : 'error')
      }
    }
    void load()
    return () => request.abort()
  },[workspace,release,read,attempt])
  if (data === 'error') return <>
    <Notice tone="error">符号读取失败</Notice>
    <UiButton onClick={() => retry(n => n + 1)}>重试</UiButton>
  </>
  if (typeof data==='string') return <Feedback code={data} retry={()=>retry(n=>n+1)}/>
  if (!data || data.workspace !== workspace || data.release !== release) return <Notice>读取符号…</Notice>
  const visible = data.declarations.filter(item => (!module || item.module === module) && (!target || item.target === target))
  const matches = data.declarations.filter(item => selection === symbolKey(item) || selection === item.declaration)
  const selected = matches.length === 1 ? matches[0] : undefined
  function choose(id?:string) {
    navigate({page:'knowledge',context,selection:id})
  }
  return <div className="workspace-content">
    <div className="workspace-line">
      <Field label="模块" value={module} onValueChange={nextValue=> {setModule(nextValue); choose()}}>
        <Field.Option value="">全部</Field.Option>
        {[...new Set(data.declarations.map(d => d.module))].map(id => <Field.Option key={id}>{id}</Field.Option>)}
      </Field>
      <Field label="构建目标" value={target} onValueChange={nextValue=> {setTarget(nextValue); choose()}}>
        <Field.Option value="">全部</Field.Option>
        {[...new Set(data.declarations.map(d => d.target))].map(id => <Field.Option key={id}>{id}</Field.Option>)}
      </Field>
    </div>
    {data.coverage !== 'complete' && <Notice>声明与引用 · {data.coverage === 'partial' ? '部分覆盖' : '覆盖范围未知'}</Notice>}
    <div className="knowledge-grid">
      <div className="repository-list" role="group" aria-label="声明列表">
        {visible.map(d => <UiButton key={symbolKey(d)} className="repository-row" aria-pressed={d === selected}
          onClick={() => choose(symbolKey(d))}>
          <code>{d.signature}</code><small>{d.module} · {d.target} · {d.declaration}</small>
        </UiButton>)}
        {!visible.length && <Notice>无匹配声明</Notice>}
      </div>
      <div>
        {!selected ? selection && <Notice>{matches.length > 1 ? '请按目标选择声明'
          : '声明不可用'}</Notice> : <>
          <h2>{selected.signature}</h2>
          <small>{selected.target} · {selected.location}</small>
          <div className="workspace-line">
            <UiButton onClick={() => navigate({page:'calls',context,selection:symbolKey(selected)})}>查看调用</UiButton>
            <UiButton onClick={() => navigate({page:'honey',context,selection:selected.honey})}>查看声明蜜</UiButton>
          </div>
          <h2>引用位置</h2>
          {!selected.references.length && <Notice>无引用记录</Notice>}
          {selected.references.map(ref => <div key={ref.id} className="repository-row">
            <code>{ref.location}</code>
            {ref.kind === 'ambiguous' ? <p>歧义 · 候选 {ref.candidates.join('、')}</p>
              : ref.kind === 'bound' ? <p>已绑定 · {ref.declaration}</p> : <p>未绑定</p>}
            <UiButton onClick={() => navigate({page:'honey',context,selection:ref.honey})}>查看引用蜜</UiButton>
          </div>)}
          <DocumentReader context={context} fragments={selected.fragments}/>
        </>}
      </div>
    </div>
  </div>
}
