import {Button as UiButton} from '../../components/ui/Button'
import {useLayoutEffect,useRef,useState,type KeyboardEvent} from 'react'
import {ArrowLeftRight,ChevronDown,GitCompare,RefreshCw} from 'lucide-react'
import {ServiceError,type Release,type Service} from '../../api/contracts'
import type {CallSource} from '../../api/callSource'
import type {Management} from '../../api/repositoryManagement'
import AIDiffReview,{DiffPages,type DiffLine} from '../../components/kokonutui/ai-diff-review'
import {composing} from '../../navigation/keyboard'
import {Field,Notice} from '../../ui/Controls'
import {Feedback} from '../../ui/feedback/Feedback'
import {useRevoked} from '../honey/grant'
import {CallExcerpt} from '../honey/CallExcerpt'
import {usePageReturn} from '../reading'
import {useWindow} from '../useWindow'
import type {HistoryHost} from '../versions/ReleasePicker'
import {Evidence,ReleaseMatrix} from './ReleaseMatrix'

type ReadCompare=NonNullable<Management['compare']>
const rules={
  R50:['延续候选',2], R49:['人工裁定',3], R53:['绑定丢失',1], R70:['使用点消失',1],
  R71:['潜在不兼容',3], R83:['迁移建议',2], R84:['迁移意见冲突',1], R85:['缺少迁移意见',1],
} as const
type Rule=keyof typeof rules
type Anchor={args:[string,string,string];honey_id:string}
type Position={args:[string,string];honey_id:string}
type Row={key:string;rule:Rule;line:DiffLine;before?:string;after?:string;use?:string;call?:Anchor;
  anchors?:{before:Position;after:Position}}
const decimal=(id:unknown):id is string=>typeof id==='string'&&/^(0|[1-9][0-9]*)$/.test(id)

function position(value:unknown):Position{
  if(!value||typeof value!=='object'||Object.keys(value).length!==2||
     !('args' in value)||!('honey_id' in value)||!Array.isArray(value.args)||
     value.args.length!==2||!value.args.every(decimal)||
     typeof value.honey_id!=='string'||!/^[0-9a-f]{64}$/.test(value.honey_id))
    throw new ServiceError('BAD_FRAME')
  return {args:[value.args[0],value.args[1]],honey_id:value.honey_id}
}

function anchor(rule:Rule,value:unknown):Anchor{
  if((rule!=='R53'&&rule!=='R70'&&rule!=='R71')||!value||typeof value!=='object'||
     Object.keys(value).length!==2||!('args' in value)||!('honey_id' in value)||
     !Array.isArray(value.args)||value.args.length!==3||!value.args.every(decimal)||
     typeof value.honey_id!=='string'||!/^[0-9a-f]{64}$/.test(value.honey_id))
    throw new ServiceError('BAD_FRAME')
  const [target,site,callee]=value.args
  return {args:[target,site,callee],honey_id:value.honey_id}
}

// The management capability can rotate independently of the reading scope.
// Keep return points separate even when both desktop sessions use the same URL.
const sessions=new WeakMap<Management,number>()
let sequence=0
function sessionId(management:Management){
  let id=sessions.get(management)
  if(id===undefined){id=++sequence;sessions.set(management,id)}
  return id
}
const columns=['relation','before','after','use','conclusion'] as const

// IDs belong to this change archive. They cannot be joined to dictionary
// entries in another release or used as honey IDs.
function decode(raw:string):Row {
  let value:unknown
  try {value=JSON.parse(raw)} catch {throw new ServiceError('BAD_FRAME')}
  if(!value||typeof value!=='object'||Object.keys(value).length!==('call' in value||'anchors' in value?3:2)||
    !('relation' in value)||!('arguments_after_change' in value)||
    typeof value.relation!=='string'||!Object.hasOwn(rules,value.relation)||
    raw.split(':').length!==('call' in value?6:'anchors' in value?10:3)) throw new ServiceError('BAD_FRAME')
  const rule=value.relation as Rule
  const args=value.arguments_after_change
  const [text,arity]=rules[rule]
  if(!Array.isArray(args)||args.length!==arity||!args.every(decimal))
    throw new ServiceError('BAD_FRAME')
  const [a,b,c]=args
  if('anchors' in value){
    const pair=value.anchors
    if(rule!=='R49'||c!=='1'||!pair||typeof pair!=='object'||Object.keys(pair).length!==2||
       !('before' in pair)||!('after' in pair))throw new ServiceError('BAD_FRAME')
    const before=position(pair.before),after=position(pair.after)
    // Only the target package owns the change IDs. A baseline position
    // can legitimately have a different ID from the archived old endpoint.
    if(after.args[1]!==b)throw new ServiceError('BAD_FRAME')
    return {rule,key:JSON.stringify([rule,...args]),before:a,after:b,anchors:{before,after},
      line:{type:'context',text:'确认延续'}}
  }
  const common={rule,key:JSON.stringify([rule,...args]),...('call' in value?{call:anchor(rule,value.call)}:{})}
  switch(rule){
    case 'R50':return {...common,before:a,after:b,line:{type:'review',text}}
    case 'R49':
      if(c!=='0'&&c!=='1')throw new ServiceError('BAD_FRAME')
      return {...common,before:a,after:b,line:c==='1'
        ?{type:'context',text:'确认延续 · 位置不可比较'}:{type:'rejected',text:'否决延续'}}
    case 'R53':
    case 'R70':return {...common,use:a,line:{type:'remove',text}}
    case 'R71':return {...common,before:a,after:b,use:c,line:{type:'change',text}}
    case 'R83':return {...common,use:a,after:b,line:{type:'after',text:'建议迁移至目标对象'}}
    case 'R84':return {...common,use:a,line:{type:'rejected',text}}
    case 'R85':return {...common,use:a,line:{type:'review',text}}
  }
}

// Only a host-supplied anchor can open an excerpt. Segmented values keep
// their own paging keys when focus is already inside a fragment.
function moveCell(event:KeyboardEvent<HTMLTableElement>){
  if(event.defaultPrevented||event.altKey||event.ctrlKey||event.metaKey||event.shiftKey)return
  if(composing(event.nativeEvent)){
    if(event.key==='Enter'||event.key===' ')event.preventDefault()
    return
  }
  if(!(event.target instanceof HTMLElement))return
  const cell=event.target.closest<HTMLTableCellElement>('tbody td,tbody th')
  const row=cell?.parentElement
  if(!cell||!(row instanceof HTMLTableRowElement)||row.parentElement!==event.currentTarget.tBodies[0])return
  if(event.target!==cell){
    if(event.key==='Escape'){
      event.preventDefault()
      cell.focus()
    }
    return
  }
  const column=cell.cellIndex
  const index=row.sectionRowIndex
  const rows=event.currentTarget.tBodies[0].rows
  let target:HTMLElement|null|undefined
  switch(event.key){
    case 'ArrowUp':target=rows[index-1]?.cells[column];break
    case 'ArrowDown':target=rows[index+1]?.cells[column];break
    case 'ArrowLeft':target=row.cells[column-1];break
    case 'ArrowRight':target=row.cells[column+1];break
    case 'Home':target=row.cells[0];break
    case 'End':target=row.cells[row.cells.length-1];break
    case 'Escape':{
      const toggle=cell.querySelector<HTMLButtonElement>('button[data-call-toggle][aria-expanded="true"]')
      if(toggle){
        event.preventDefault()
        toggle.click()
      }
      return
    }
    case 'Enter':{
      const toggle=cell.querySelector<HTMLButtonElement>('button[data-call-toggle]')
      if(toggle){
        event.preventDefault()
        toggle.focus()
        if(toggle.getAttribute('aria-expanded')==='false')toggle.click()
        else cell.querySelector<HTMLElement>('pre,button[aria-describedby]')?.focus()
        return
      }
      target=cell.querySelector<HTMLElement>('[tabindex="0"]')
      break
    }
    default:return
  }
  event.preventDefault()
  target?.focus()
}

type MatrixProps=Release & {
  service:Service
  source?:CallSource
  other:string;read:ReadCompare;scope:string;initialFilter:string;rememberPair:(filter:string)=>void
}
function Differences({workspace,release,other,read,scope,initialFilter,rememberPair,source,service}:MatrixProps){
  const [attempt,retry]=useState(0)
  const [filter,setFilter]=useState(initialFilter)
  const table=useRef<HTMLTableElement>(null)
  const [focus,setFocus]=useState<{key:string;column:number}>()
  const page=useWindow<Row>(['differences',workspace,release,other,String(attempt)],async(cursor,signal)=>{
    const pair={workspace,release,other_release:other}
    const result=await read(cursor===undefined?pair:{...pair,cursor},signal)
    if(result.release!==release||result.other_release!==other)throw new ServiceError('BAD_FRAME')
    return {items:result.differences.map(decode),next_cursor:result.next_cursor,coverage:'complete'}
  },row=>row.key)
  const rows=page.rows.filter(row=>!filter||row.rule===filter)
  const remember=usePageReturn(JSON.stringify([scope,release,other,filter]),page,id=>{
    const [key,column]=JSON.parse(id) as [string,typeof columns[number]]
    const index=rows.findIndex(row=>row.key===key)
    const node=table.current?.tBodies[0]?.rows[index]?.cells[columns.indexOf(column)]
    if(!node)return false
    node.focus()
    return document.activeElement===node
  })
  // Capture only navigation originating inside this matrix. A neighboring
  // relation table may have its own pending return on the same page.
  useLayoutEffect(()=>{
    const from=location.hash
    function leaving(){
      if(location.hash===from)return
      const cell=document.activeElement?.closest<HTMLTableCellElement>('tbody td,tbody th')
      const row=cell?.parentElement
      if(!cell||!(row instanceof HTMLTableRowElement)||row.parentElement!==table.current?.tBodies[0])return
      const item=rows[row.sectionRowIndex]
      if(!item)return
      rememberPair(filter)
      remember(JSON.stringify([item.key,columns[cell.cellIndex]]))
    }
    const events=['triai:navigate','popstate','hashchange']
    for(const event of events)window.addEventListener(event,leaving,true)
    return ()=>{for(const event of events)window.removeEventListener(event,leaving,true)}
  },[rows,filter,remember,rememberPair])
  if(page.failure==='BAD_QUERY')return <Notice>不可比较 · 当前方向没有可用对照</Notice>
  if(page.failure==='NO_RELEASE')return <Notice>不可比较 · 所选发布不可用</Notice>
  if(page.failure)return <Feedback code={page.failure} retry={()=>retry(n=>n+1)}/>
  const current=focus&&rows.some(row=>row.key===focus.key)?focus:{key:rows[0]?.key,column:0}
  const cell=(row:Row,column:number)=>({
    'data-column':columns[column],
    tabIndex:row.key===current.key&&column===current.column?0:-1,
    onFocus:()=>setFocus({key:row.key,column}),
  })
  return <>
    <div className="workspace-line">
      <Field label="差异类型" value={filter} onValueChange={nextValue=>setFilter(nextValue)}>
        <Field.Option value="">全部</Field.Option>
        {Object.entries(rules).map(([rule,[label]])=><Field.Option value={rule} key={rule}>{label}</Field.Option>)}
      </Field>
      <span role="status">{page.busy?'读取差异…':'已载入 '+page.rows.length+' 条 · 显示 '+rows.length+' 条'}</span>
    </div>
    {rows.length>0?<div className="workspace-table">
      <table ref={table} aria-label="版本差异" onKeyDown={moveCell}>
        <thead><tr>{['关系','原对象','目标对象','使用点','结论与建议'].map(label=>
          <th key={label} scope="col">{label}</th>)}</tr></thead>
        <tbody>{rows.map(row=><tr key={row.key} data-relation={row.rule}>
          <th scope="row" {...cell(row,0)}>{row.rule}</th>
          <td {...cell(row,1)}>{row.before!==undefined?<DiffPages type="before" label="原对象" text={row.before}/>:'—'}
            {row.anchors&&<Evidence workspace={workspace} release={release} side="基线" service={service}
              rule="R04" args={row.anchors.before.args} expectedHoney={row.anchors.before.honey_id}/>}
          </td>
          <td {...cell(row,2)}>{row.after!==undefined?<DiffPages type="after" label="目标对象" text={row.after}/>:'—'}
            {row.anchors&&<Evidence workspace={workspace} release={other} side="目标" service={service}
              rule="R04" args={row.anchors.after.args} expectedHoney={row.anchors.after.honey_id}/>}
          </td>
          <td {...cell(row,3)}>{row.use!==undefined?<DiffPages type="context" label="使用点" text={row.use}/>:'—'}
            {row.call&&source&&<CallExcerpt inCell source={source} binding={{
              workspace,release:other,relation:'R18',rule_version:'triai/1',member:true,...row.call,
            }}/>}
          </td>
          <td {...cell(row,4)}><AIDiffReview {...row.line}/></td>
        </tr>)}</tbody>
      </table>
    </div>:!page.busy&&<Notice>{page.cursor?'已载入的差异中没有匹配项。':filter?'没有匹配项。':'未返回差异记录。'}</Notice>}
    {page.cursor&&<UiButton disabled={page.busy} onClick={page.more}><ChevronDown aria-hidden="true"/>更多差异</UiButton>}
  </>
}

function SelectPair({context,history,read,session,source,service}:{context:Release;history:HistoryHost;read:ReadCompare;session:number;source?:CallSource;service:Service}){
  const {workspace,release}=context
  const [left,baseline]=useState(release)
  const [right,destination]=useState('')
  const [initialFilter,restoreFilter]=useState('')
  const scope=JSON.stringify(['native-compare',session,workspace,release,location.hash])
  const [revision,refresh]=useState(0)
  const page=useWindow<string>(['compare-history',workspace,release,String(revision)],async(cursor,signal)=>{
    const result=await history.history(cursor===undefined?{workspace}:{workspace,cursor},signal)
    if(result.workspace!==workspace||result.releases.some(id=>!id||!result.details.has(id)))
      throw new ServiceError('BAD_FRAME')
    return {items:result.releases,next_cursor:result.next_cursor,coverage:'complete'}
  },id=>id)
  const remember=usePageReturn(scope,page,id=>{
    const [before,after,filter]=JSON.parse(id) as [string,string,string]
    if(![before,after].every(id=>id===release||page.rows.includes(id)))return false
    baseline(before)
    destination(after)
    restoreFilter(filter)
    return true
  })
  function restart(){baseline(release);destination('');restoreFilter('');refresh(n=>n+1)}
  if(page.failure)return <Feedback code={page.failure} retry={restart}/>
  const releases=[release,...page.rows.filter(id=>id!==release)]
  const selected=left!==right&&releases.includes(left)&&releases.includes(right)
  function exchange(){restoreFilter('');baseline(right);destination(left)}
  return <>
    <div className="workspace-line">
      <Field label="基线发布" value={left} onValueChange={nextValue=>{restoreFilter('');baseline(nextValue)}}>
        {releases.map(id=><Field.Option key={id} value={id}>{id}</Field.Option>)}
      </Field>
      <UiButton disabled={!selected} onClick={exchange}><ArrowLeftRight aria-hidden="true"/>交换方向</UiButton>
      <Field label="目标发布" value={right} disabled={releases.length<2} onValueChange={nextValue=>{restoreFilter('');destination(nextValue)}}>
        <Field.Option value="">选择发布</Field.Option>
        {releases.map(id=><Field.Option key={id} value={id}>{id}</Field.Option>)}
      </Field>
      {page.cursor&&<UiButton disabled={page.busy} onClick={page.more}><ChevronDown aria-hidden="true"/>更多发布</UiButton>}
      <UiButton disabled={page.busy} onClick={restart}><RefreshCw aria-hidden="true"/>刷新历史</UiButton>
    </div>
    {page.busy&&<Notice>读取发布历史…</Notice>}
    {!page.busy&&!page.cursor&&releases.length===1&&<Notice>没有其他已授权发布。</Notice>}
    {left===right&&<Notice>请选择两个不同的发布</Notice>}
    {selected&&<>
      <ReleaseMatrix workspace={workspace} left={left} right={right} service={service}/>
      <Differences key={JSON.stringify([scope,left,right])} workspace={workspace} release={left} other={right} read={read} source={source} service={service}
        scope={scope} initialFilter={initialFilter} rememberPair={filter=>remember(JSON.stringify([left,right,filter]))}/>
    </>}
  </>
}

export function NativeCompare({context,management,service}:{context:Release;management:Management;service:Service}){
  const revoked=useRevoked(management.grant)
  const sourceRevoked=useRevoked(management.source?.grant)
  // Retire both cursor chains on grant replacement, even at the same release.
  const [binding,bind]=useState({management,epoch:0})
  if(binding.management!==management){
    bind({management,epoch:binding.epoch+1})
    return null
  }
  if(revoked||management.workspace!==context.workspace)return <Feedback code="FORBIDDEN"/>
  const {history,compare}=management
  const source=!sourceRevoked&&management.source?.workspace===context.workspace&&
    management.repositories.length===1&&management.repositories[0]===management.source.repository
    ?management.source:undefined
  if(!history||!compare)return <Notice>{!history?'未获发布历史授权。':'未获版本比较授权。'}</Notice>
  return <section className="workspace-content" aria-label="双版本对照">
    <h2 className="workspace-line"><GitCompare aria-hidden="true"/>版本对照</h2>
    <SelectPair key={JSON.stringify([context.workspace,context.release,binding.epoch,location.hash])}
      context={context} history={history} read={compare} session={sessionId(management)} source={source} service={service}/>
  </section>
}
