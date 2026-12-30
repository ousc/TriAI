import {Button as UiButton} from '../../components/ui/Button'
import { useRef, useState } from 'react'
import { ServiceError, type Inputs, type Outputs, type Release } from '../../api/contracts'
import { Notice } from '../../ui/Controls'
import { Field } from '../../ui/Controls'
import { useWindow } from '../useWindow'
import { useRowWindow } from '../useRowWindow'
import { composing } from '../../navigation/keyboard'
import { symbolKey } from '../knowledge/SymbolReader'
import { CallInspector, type Hop } from './CallInspector'
import './calls.css'

type Direction = Inputs['calls']['direction']
type Symbol = {target:string; symbol:string; name:string}
export type CallEdge = Outputs['calls']['items'][number] & {hop:Hop}
export type CallHost = {
  roots(context:Release):readonly Symbol[]
  read(request: Inputs['calls'],signal:AbortSignal):Promise<Omit<Outputs['calls'],'items'> & {items:CallEdge[]}>
}
type Node = Symbol & {path:string}
type Selection = {path:string;edge:CallEdge}
type Props = {
  context:Release; host:CallHost; direction:Direction; ancestors:Node[]
  select:(selection:Selection)=>void; selected?:string; jump:(path:string)=>void
}
function Branch({context,host,direction,ancestors,select,selected,jump}:Props) {
  const parent = ancestors[ancestors.length-1]
  const [opened,setOpened] = useState(new Set<string>())
  const incoming = direction === 'incoming'
  const identity = (row:CallEdge) => JSON.stringify([row.caller,row.callee,row.site,row.hop.target,row.honey_id])
  const page = useWindow<CallEdge>([context.workspace,context.release,direction,parent.target,parent.symbol,parent.path],async (cursor,signal) => {
    const result = await host.read({...context,scope:'direct',direction,target:parent.target,
      symbol:parent.symbol,...(cursor === undefined ? {} : {cursor})},signal)
    if (result.workspace !== context.workspace || result.release !== context.release ||
      result.items.some(edge => (incoming ? edge.callee : edge.caller) !== parent.symbol)) throw new ServiceError('BAD_FRAME')
    return result
  },identity)
  const windowed=useRowWindow(page.rows,40)
  return <div {...windowed.frame} aria-label={'调用列表 '+parent.name}>
  <ul className="call-rows" style={windowed.spacer}>
    {windowed.rows.map((edge,index) => {
      const symbol = incoming ? edge.caller : edge.callee
      const {target,name} = edge.hop
      const path = parent.path + '/' + encodeURIComponent(identity(edge))
      const ancestor = ancestors.find(node => node.symbol === symbol && node.target === target)
      const open = opened.has(path)
      const position=windowed.start+index
      function toggle() {
        if (ancestor) return jump(ancestor.path)
        const next = new Set(opened)
        if (open) next.delete(path)
        else next.add(path)
        setOpened(next)
      }
      return <li key={path} data-read-row={position} aria-posinset={position+1} aria-setsize={page.cursor===null?page.rows.length:-1}>
        <div className="call-line">
          {ancestor ? <UiButton onClick={() => jump(ancestor.path)}>递归至 {ancestor.name}</UiButton> :
            <UiButton aria-expanded={open} aria-label={(open?'折叠 ':'展开 ')+name} onClick={toggle}>{open?'−':'+'}</UiButton>}
          <UiButton data-call-path={path} aria-pressed={selected === path}
            data-read-index={position} aria-expanded={ancestor?undefined:open}
            onKeyDown={event=>{
              if (composing(event.nativeEvent) || event.altKey || event.metaKey || event.ctrlKey) return
              if (event.key==='ArrowRight') {
                if (!open) toggle()
                else event.currentTarget.closest('li')?.querySelector('ul')?.querySelector<HTMLButtonElement>('[data-call-path]')?.focus()
              } else if (event.key==='ArrowLeft') {
                if (open) toggle()
                else jump(parent.path)
              } else if (event.key==='ArrowDown'||event.key==='ArrowUp') {
                windowed.focus(position+(event.key==='ArrowDown'?1:-1),'[data-call-path]')
              } else return
              event.preventDefault()
            }}
            onClick={() => select({path,edge})}>{name}<small>{edge.site ?? '位置未知'} · {target}</small></UiButton>
        </div>
        {open && !ancestor && <Branch host={host} context={context} direction={direction}
          ancestors={[...ancestors,{path,name,target,symbol}]} select={select} selected={selected} jump={jump}/>}
      </li>
    })}
    {page.partial && <li><Notice>调用覆盖不足</Notice></li>}
    {page.error && <li><Notice tone="error">{page.error}</Notice></li>}
    {page.busy ? <li>正在读取…<UiButton onClick={page.cancel}>取消读取</UiButton></li> : page.cursor !== null ?
      (!page.failure || page.action) && <li><UiButton onClick={page.more}>{page.action ?? '更多调用'}</UiButton></li> :
      !page.rows.length && !page.partial && !page.failure && <li>{incoming?'无调用方':'无被调用方'}</li>}
  </ul></div>
}

function Tree({context,host,root,direction}:{context:Release;host:CallHost;root:Symbol;direction:Direction}) {
  const container = useRef<HTMLDivElement>(null)
  const [selected,select] = useState<Selection>()
  function jump(path:string) {
    const buttons = container.current?.querySelectorAll<HTMLButtonElement>('[data-call-path]')
    const target = buttons && [...buttons].find(button=>button.dataset.callPath === path)
    target?.focus()
  }
  return <div className="explorer-grid" ref={container}>
    <div className="call-scroll">
      <UiButton data-call-path="root" onKeyDown={e=>{
        if (e.key==='ArrowRight' && !composing(e.nativeEvent)) {
          e.preventDefault()
          container.current?.querySelector<HTMLButtonElement>('ul [data-call-path]')?.focus()
        }
      }} onClick={() => select(undefined)}>{root.name} · {root.target}</UiButton>
      <Branch context={context} host={host} direction={direction} ancestors={[{...root,path:'root'}]}
        select={select} selected={selected?.path} jump={jump}/>
    </div>
    {selected && <CallInspector key={selected.path} context={context} hop={selected.edge.hop} honey={selected.edge.honey_id}/>}
  </div>
}
export function CallHierarchy({context,host,selection}:{context:Release;host:CallHost;selection?:string}) {
  const roots = host.roots(context)
  const id = (row:Symbol) => symbolKey({target:row.target,declaration:row.symbol})
  const [start,setStart] = useState(selection ?? (roots.length ? id(roots[0]) : ''))
  const [direction,setDirection] = useState<Direction>('outgoing')
  const root = roots.find(row=>id(row) === start)
  return <div className="workspace-content">
    <div className="workspace-line">
      <Field label="起点" value={start} onValueChange={nextValue=>setStart(nextValue)}>
        {!root && <Field.Option value={start}>选择声明</Field.Option>}
        {roots.map(row=><Field.Option key={id(row)} value={id(row)}>{row.name} · {row.target}</Field.Option>)}
      </Field>
      <div className="call-line">
        <UiButton aria-pressed={direction==='incoming'} onClick={()=>setDirection('incoming')}>调用方</UiButton>
        <UiButton aria-pressed={direction==='outgoing'} onClick={()=>setDirection('outgoing')}>被调用方</UiButton>
      </div>
    </div>
    {root ? <Tree key={JSON.stringify([context,start,direction])} context={context} host={host} root={root} direction={direction}/>
      : <Notice>起点不可用</Notice>}
  </div>
}
