import {Button as UiButton} from '../components/ui/Button'
import { Select } from '@/components/ui/Select'
import {useEffect,useId,useRef,useState} from 'react'
import {ServiceError,type Context,type ErrorCode,type Release,type Service} from '../api/contracts'
import {navigate} from '../navigation/routes'
import {Notice} from '../ui/Controls'
import {BrandScene} from '../ui/brand'
import Loader from '../components/kokonutui/loader'
import {ResultAnnouncement} from '../ui/accessibility/Reading'
import {Feedback} from '../ui/feedback/Feedback'
import {useReadingFilter,usePageReturn} from './reading'
import {composing} from '../navigation/keyboard'
import {useWindow} from './useWindow'
import AIDiffReview,{ChangeBar,type DiffLine} from '../components/kokonutui/ai-diff-review'

type Projection={label:string; columns:string[]; states?:string[]}
const columns={
  R01:{label:'当前提交',columns:['工作区','仓库','修订']},
  R02:{label:'依赖版本',columns:['工作区','模块','依赖','修订']},
  R48:{label:'比较清单',columns:['变更','基线快照','目标快照']},
  R51:{label:'主张变化',columns:['变更','主张','变化'],states:['撤回','新增','依据改变']},
  R54:{label:'差异来源',columns:['变更','主张','蜜']},
  R64:{label:'文档复核',columns:['变更','片段','主张']},
  R68:{label:'已否决提议',columns:['快照','候选','主张']},
  R69:{label:'候选全部排除',columns:['快照','片段','主张']},
  R76:{label:'任务记录',columns:['快照','任务','状态'],states:['待处理','完成无结果','失败','完成有结果']},
  R77:{label:'状态冲突',columns:['快照','任务']},
} satisfies Record<string,Projection>
type Relation=keyof typeof columns
const groups={
  repositories:['R01','R02'],
  compare:['R48','R51','R54'],
  review:['R64','R68','R69'],
  tasks:['R76','R77'],
} satisfies Record<string,Relation[]>
type Props={page:keyof typeof groups;service:Service;context:Context;selection?:string}

function EmptyRelation({relation}:{relation:Relation}) {
  const honey=relation==='R54'||relation==='R64'||relation==='R68'||relation==='R69'
  const compact=relation==='R01'||relation==='R02'||relation==='R76'||relation==='R77'
  return <div className="aux-line">
    <BrandScene variant={honey?'honey':'sync'} staticFrame style={{width:honey?44:compact?56:88}}/>
    <Notice>{relation==='R69'?'暂无候选全部排除的主张':'暂无'+columns[relation].label}</Notice>
  </div>
}

function claimChange(code:string):DiffLine {
  const type=code==='0'?'remove':code==='1'?'add':code==='2'?'change':'context'
  return {type,text:type==='context'?'未知状态':columns.R51.states[Number(code)]}
}

function value(relation:Relation,column:number,field:string) {
  if (relation==='R51' && column===2) return <AIDiffReview {...claimChange(field)}/>
  if (relation==='R76' && column===2) return columns.R76.states[Number(field)]??'未知状态'
  // A snapshot pair does not imply an addition or removal. Only R51 names the change.
  const type=relation==='R48' && column===1?'before':relation==='R48' && column===2?'after':
    relation==='R54' && column===2?'evidence':relation==='R64' && column===1?'review':
    relation==='R68' && column===1?'rejected':null
  return <code>{type?<AIDiffReview type={type} text={field}/>:field}</code>
}

function ExplainRow({scope,service,relation,args,remember,description}:{
  scope:Release;service:Service;relation:Relation;args:string[]
  remember:(id:string)=>void;description:string
}) {
  const [busy,setBusy]=useState(false)
  const [failed,setFailed]=useState<ErrorCode>()
  const active=useRef<AbortController|null>(null)
  useEffect(()=>()=>active.current?.abort(),[])
  async function open() {
    if (active.current) return
    const request=new AbortController()
    active.current=request
    setBusy(true)
    setFailed(undefined)
    try {
      const reply=await service.call('explain',{...scope,subject:{relation,args},view:'summary'},request.signal)
      if(request.signal.aborted) return
      const result=reply.result
      if (result.view!=='summary'||result.relation!==relation||!result.member||
        JSON.stringify(result.args)!==JSON.stringify(args)) throw new ServiceError('BAD_FRAME')
      remember(JSON.stringify(args))
      navigate({page:'honey',context:scope,selection:result.honey_id})
    } catch (error) {
      if (!request.signal.aborted) setFailed(error instanceof ServiceError?error.code:'UNAVAILABLE')
    } finally {
      active.current=null
      if (!request.signal.aborted) setBusy(false)
    }
  }
  if(failed) return <Feedback code={failed} retry={open}/>
  return <UiButton data-explain="" aria-describedby={description} disabled={busy} onClick={open}>{busy?'核对中…':'查看蜜'}</UiButton>
}

function Table({context,service,relation,change}:{context:Context;service:Service;relation:Relation;change:string}) {
  const {workspace,release}=context
  const scope={workspace,release}
  const schema:Projection=columns[relation]
  const filter=schema.columns[0]==='变更' && change ? change : null
  const table=useRef<HTMLTableElement>(null)
  const prefix=useId()
  const page=useWindow<string[]>([workspace,release,relation,filter??''],async(cursor,signal)=>{
    const args=schema.columns.map((_,i)=>i===0 ? filter : null)
    const {result}=await service.call('query',{...scope,request:{op:'select',relation,args,limit:40,
      ...(cursor===undefined?{}:{cursor})}},signal)
    if(result.op!=='select'||result.rows.some(row=>row.length!==args.length||
      (filter!==null&&row[0]!==filter))) throw new ServiceError('BAD_FRAME')
    return {items:result.rows,coverage:'complete',next_cursor:result.next_cursor}
  },row=>JSON.stringify(row))
  const remember=usePageReturn(JSON.stringify(['published',relation,filter]),page,id=>{
    const index=page.rows.findIndex(row=>JSON.stringify(row)===id)
    const button=table.current?.tBodies[0]?.rows[index]?.querySelector<HTMLButtonElement>('button[data-explain]')
    if(!button||button.disabled)return false
    button.focus()
    return true
  })
  return <>
    <ResultAnnouncement count={page.rows.length} label={schema.label}/>
    {relation==='R51' && <ChangeBar lines={page.rows.map(row=>claimChange(row[2]))}/>}
    {!!page.rows.length && <div className="workspace-table"><table ref={table} aria-label={schema.label}
      onKeyDown={e=>{
        if(!(e.target instanceof HTMLButtonElement))return
        if(composing(e.nativeEvent)){
          if(e.key==='Enter'||e.key===' ')e.preventDefault()
          return
        }
        if(e.altKey||e.metaKey||e.ctrlKey||e.shiftKey)return
        const row=e.target.closest('tr')
        if(!row)return
        const index=[...row.querySelectorAll('button')].indexOf(e.target)
        const vertical=e.key==='ArrowDown'||e.key==='ArrowUp'
        const horizontal=e.key==='ArrowLeft'||e.key==='ArrowRight'
        if(!horizontal&&!vertical)return
        const step=e.key==='ArrowDown'||e.key==='ArrowRight'?1:-1
        const next=vertical?e.currentTarget.tBodies[0].rows[row.sectionRowIndex+step]:row
        const button=next?.querySelectorAll('button')[index+(horizontal?step:0)]
        if(button&&!button.disabled){e.preventDefault();button.focus()}
      }}>
      <thead><tr>{schema.columns.map(label=><th key={label} scope="col">{label}</th>)}<th scope="col">依据</th></tr></thead>
      <tbody>{page.rows.map((row,n)=><tr key={JSON.stringify(row)}>
        {row.map((field,i)=><td key={i} id={prefix+'-'+n+'-'+i}>{value(relation,i,field)}</td>)}
        <td><div className="aux-line"><ExplainRow scope={scope} service={service} relation={relation} args={row}
          remember={remember} description={row.map((_,i)=>prefix+'-'+n+'-'+i).join(' ')}/>
          {schema.columns[0]==='变更'&&context.changes.includes(row[0])&&<>
            <UiButton onClick={()=>navigate({page:'impact',context:scope,selection:row[0]})}>查看影响</UiButton>
            <UiButton onClick={()=>navigate({page:relation==='R64'?'compare':'review',context:scope,selection:row[0]})}>
              {relation==='R64'?'查看差异':'复核文档'}
            </UiButton>
          </>}
        </div></td>
      </tr>)}</tbody>
    </table></div>}
    {page.busy ? <div className="aux-line">
      <Loader title="正在读取…" size="sm" className="flex-row p-0"/>
      <UiButton onClick={page.cancel}>取消读取</UiButton>
    </div> :
      page.failure ? <Feedback code={page.failure} retry={page.more}/> :
      page.cursor ? <UiButton onClick={page.more}>加载更多</UiButton> :
      !page.rows.length && <EmptyRelation relation={relation}/>}
  </>
}

export function PublishedRelations({page,context,service,selection}:Props) {
  const choices:Relation[]=groups[page]
  const [relation,choose]=useReadingFilter<Relation>('relation.'+page+'.'+(selection??''),choices[0])
  const change=page==='review'||page==='compare'?selection:undefined
  const valid=!change || context.changes.includes(change)
  const {workspace,release}=context
  return <div className="aux">
    <div className="aux-line">
      {choices.map(id=><UiButton key={id} onClick={()=>choose(id)} aria-pressed={id===relation}>{columns[id].label}</UiButton>)}
      {columns[relation].columns[0]==='变更' && <label>变更集
        <Select aria-label="变更集" value={change??''} onValueChange={nextValue=>navigate({page,context:{workspace,release},
          selection:nextValue||undefined})}>
          <Select.Option value="">全部变更</Select.Option>
          {!valid && <Select.Option value={change}>未登记</Select.Option>}
          {context.changes.map(id=><Select.Option key={id}>{id}</Select.Option>)}
        </Select></label>}
    </div>
    {valid || columns[relation].columns[0]!=='变更'?
      <Table key={relation} context={context} service={service} relation={relation} change={change??''}/> :
      <Notice tone="error">变更不可用</Notice>}
  </div>
}
