import {Button as UiButton} from '../../components/ui/Button'
import {Disclosure} from '../../components/ui/Disclosure'
import { Checkbox } from '../../components/ui/Fields'
import { useId,useMemo,useState } from 'react'
import {ChevronDown,ChevronUp} from 'lucide-react'
import type { LocalInput, LocalOutput } from '../../api/local.generated'
import { ServiceError, type Release } from '../../api/contracts'
import { navigate } from '../../navigation/routes'
import { Field, Notice } from '../../ui/Controls'
import { useWindow } from '../useWindow'
import { composing } from '../../navigation/keyboard'
import { useRowWindow } from '../useRowWindow'
import { useReadingFilter, usePageReturn } from '../reading'
import { ContinuityDetail,type Continuity } from './ContinuityDetail'
import AIDiffReview,{DiffPages,diffPreview} from '../../components/kokonutui/ai-diff-review'

const labels = {added:'新增',withdrawn:'撤回',changed:'变更',same:'未变',unknown:'不可比较'}
type Cell = {value:string;honey:string} | null
export type Difference = {
  repository:string; symbol:string; relation:string; id:string; status:keyof typeof labels
  before:Cell; after:Cell; continuity:readonly Continuity[]
}
export type CompareHost = {
  releases(workspace:string):readonly string[]
  read(input:LocalInput['compare'],signal:AbortSignal):Promise<Omit<LocalOutput['compare'],'differences'> & {
    workspace:string; differences:Difference[];coverage:'complete'|'partial'|'unknown'
  }>
}

function Matrix({context,host,other,changesOnly}:{context:Release;host:CompareHost;other:string;changesOnly:boolean}) {
  const statusId=useId()
  const page = useWindow<Difference>([context.workspace,context.release,other],async (cursor,signal)=>{
    const result = await host.read({...context,other_release:other,...(cursor===undefined ? {} : {cursor})},signal)
    if (result.workspace!==context.workspace || result.release!==context.release || result.other_release!==other)
      throw new ServiceError('BAD_FRAME')
    return {...result,items:result.differences}
  },row=>row.id)
  const ordered=useMemo(()=>{
    const groups = new Map<string,Difference[]>()
    for (const row of page.rows) {
      if (changesOnly && (row.status === 'same' || row.status === 'unknown')) continue
      const key = JSON.stringify([row.repository,row.symbol])
      const group = groups.get(key) ?? []
      group.push(row)
      groups.set(key,group)
    }
    return [...groups.values()].flat()
  },[page.rows,changesOnly])
  const windowed=useRowWindow(ordered,66,String(changesOnly))
  const [focused,setFocused]=useState<string>()
  // Grouping and pagination may move a row. Keep the ID, never a stale index.
  const {changes,offsets}=useMemo(()=>{
    const changes:number[]=[]
    const offsets=new Map<string,number>()
    ordered.forEach((row,index)=>{
      offsets.set(row.id,changes.length)
      if(row.status!=='same'&&row.status!=='unknown'&&(row.after||row.before))changes.push(index)
    })
    return {changes,offsets}
  },[ordered])
  const offset=focused===undefined?0:offsets.get(focused)??0
  const previous=changes[offset-1]
  const next=changes[offset]!==undefined&&ordered[changes[offset]].id===focused?changes[offset+1]:changes[offset]
  function jump(index:number|undefined){
    if(index===undefined)return
    windowed.focus(index,ordered[index].after?'[data-column="after"]':'[data-column="before"]')
  }
  const cellId=(row:Difference,column:'before'|'after')=>JSON.stringify([row.id,column,row[column]?.honey])
  const remember=usePageReturn(JSON.stringify(['compare',context.release,other,changesOnly]),page,id=>{
    for(const [index,row] of ordered.entries()) {
      for(const side of ['before','after'] as const){
        if(row[side]&&cellId(row,side)===id){
          windowed.focus(index,'[data-column="'+side+'"]')
          return true
        }
      }
    }
    return false
  })
  const visible=new Map<string,Difference[]>()
  const indices=new Map<string,number>()
  windowed.rows.forEach((row,index)=>{
    const id=JSON.stringify([row.repository,row.symbol])
    const items=visible.get(id)??[]
    items.push(row)
    visible.set(id,items)
    indices.set(row.id,windowed.start+index)
  })
  function cell(row:Difference,column:'before'|'after',release:string) {
    const value=row[column]
    const index=indices.get(row.id)!
    if (!value) return '未收录'
    const type=row.status==='changed'?(column==='before'?'remove':'add'):
      row.status==='added'&&column==='after'?'add':
      row.status==='withdrawn'&&column==='before'?'remove':'context'
    const preview=diffPreview(value.value)
    const label=row.relation+' · '+(column==='before'?'基线':'目标')+' '+release
    return <><UiButton aria-describedby={statusId+'-'+index}
      data-read-index={index} data-column={column}
      onFocus={()=>setFocused(row.id)}
      aria-label={label+' · '+preview}
      onKeyDown={event=>{
        if (composing(event.nativeEvent)) {
          if(event.key==='Enter'||event.key===' ')event.preventDefault()
          return
        }
        if (event.altKey || event.ctrlKey || event.metaKey) return
        const direction=event.key
        let target=index
        let side=column
        if (direction==='ArrowLeft') side='before'
        else if (direction==='ArrowRight') side='after'
        else if (direction==='ArrowUp' || direction==='ArrowDown') {
          const step=direction==='ArrowUp'?-1:1
          do { target+=step } while (ordered[target] && !ordered[target][side])
        } else return
        event.preventDefault()
        if (ordered[target]?.[side]) windowed.focus(target,'[data-column="'+side+'"]')
      }}
      onClick={()=>{
        remember(cellId(row,column))
        navigate({page:'honey',context:{workspace:context.workspace,release},selection:value.honey})
      }}>
      <AIDiffReview text={preview} type={type}/>
    </UiButton>
    {preview!==value.value && <Disclosure label="全文">
      <DiffPages label={label} type={type} text={value.value}/>
    </Disclosure>}</>
  }
  return <>
    {page.partial && <Notice>差异不完整</Notice>}
    {!!changes.length&&<div className="aux-line" role="group" aria-label="定位变更">
      <UiButton type="button" disabled={previous===undefined} onClick={()=>jump(previous)}>
        <ChevronUp aria-hidden="true"/>上一处变更
      </UiButton>
      <UiButton type="button" disabled={next===undefined} onClick={()=>jump(next)}>
        <ChevronDown aria-hidden="true"/>下一处变更
      </UiButton>
      <span>已加载 {changes.length} 处变更</span>
    </div>}
    <div {...windowed.frame} aria-label="差异阅读区"><div style={windowed.spacer}>
    {[...visible].map(([key,rows])=><div key={key} className="workspace-content">
      <h2>{rows[0].repository} / {rows[0].symbol}</h2>
      <div className="workspace-table"><table aria-label={rows[0].repository+' / '+rows[0].symbol}>
        <thead><tr><th>关系</th><th>基线 · {context.release}</th><th>目标 · {other}</th><th>状态</th></tr></thead>
        <tbody>{rows.map(row=><tr key={row.id} data-read-row={indices.get(row.id)}>
          <th scope="row">{row.relation}</th>
          <td>{cell(row,'before',context.release)}</td><td>{cell(row,'after',other)}</td>
          <td><span id={statusId+'-'+indices.get(row.id)}>{labels[row.status]}</span>{row.continuity.length > 0 && <ContinuityDetail context={context} records={row.continuity}/>}</td>
        </tr>)}</tbody>
      </table></div>
    </div>)}
    </div></div>
    {!ordered.length && page.cursor === null && !page.partial && <Notice>无匹配项</Notice>}
    {page.error && <Notice tone="error">{page.error}</Notice>}
    {page.busy ? <><Notice>正在读取差异…</Notice><UiButton onClick={page.cancel}>取消</UiButton></> :
      page.cursor !== null && (!page.failure || page.action) && <UiButton onClick={page.more}>{page.action ?? '更多差异'}</UiButton>}
  </>
}
export function ComparePage({context,host}:{context:Release;host:CompareHost}) {
  const releases = host.releases(context.workspace)
  const [base,setBase] = useReadingFilter('compare.base',context.release)
  const [target,setTarget] = useReadingFilter('compare.target',releases.find(release=>release!==base) ?? '')
  const [changesOnly,filter] = useReadingFilter('compare.changes',false)
  const valid = base !== target && releases.includes(base) && releases.includes(target)
  return <div className="workspace-content">
    <div className="workspace-line">
      <Field label="基线" value={base} onValueChange={nextValue=>setBase(nextValue)}>
        {!releases.includes(base) && <Field.Option value={base}>不可用 · {base}</Field.Option>}
        {releases.map(item=><Field.Option key={item}>{item}</Field.Option>)}
      </Field>
      <UiButton disabled={!valid} onClick={()=>{setBase(target);setTarget(base)}}>交换版本</UiButton>
      <Field label="目标" value={target} onValueChange={nextValue=>setTarget(nextValue)}>
        {!releases.includes(target) && <Field.Option value={target}>未选择</Field.Option>}
        {releases.map(item=><Field.Option key={item}>{item}</Field.Option>)}
      </Field>
      <label><Checkbox checked={changesOnly} onCheckedChange={filter}/>仅看变更</label>
    </div>
    {valid ? <Matrix context={{workspace:context.workspace,release:base}} host={host} other={target}
      changesOnly={changesOnly} key={JSON.stringify([context.workspace,base,target])}/> :
      <Notice>{!releases.length?'暂无发布':!target?'无其他发布':base===target?'版本相同':'发布不可用'}</Notice>}
  </div>
}
