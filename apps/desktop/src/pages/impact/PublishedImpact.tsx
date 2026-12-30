import {Button as UiButton} from '../../components/ui/Button'
import {Disclosure} from '../../components/ui/Disclosure'
import { Input } from '../../components/ui/Fields'
import {useMemo,useState} from 'react'
import {ServiceError,type Context,type Service,type Release,type Outputs} from '../../api/contracts'
import {bad,digest,Evidence,More,natural,type Scope,useRows} from './Relations'
import {PublishedMigration} from './MigrationTable'
import type {Management} from '../../api/repositoryManagement'
import {symbolLocation} from '../../api/publication'
import AICitations from '../../components/kokonutui/ai-citations'
import {navigate} from '../../navigation/routes'
import {Field,Notice} from '../../ui/Controls'
import {Feedback} from '../../ui/feedback/Feedback'
import {useRevoked} from '../honey/grant'
import {same,usePinned} from '../pinned'
import {usePinTarget,useReturnFocus} from '../reading'
import {useWindow} from '../useWindow'

type Props={service:Service;context:Context;selection?:string
  syntax?:(label:string)=>{start:string;length:number}|undefined
  symbol?:Management['symbol'];symbolGrant?:AbortSignal}

type Additional='R51'|'R52'|'R64'|'R35'
const labels={R51:'主张变化',R52:'待复核查询',R64:'待复核文档',R35:'潜在消费者'}
function reason(relation:Additional,[,subject,state]:string[]){
  switch(relation){
    case 'R51':return '主张 '+subject+' · '+({0:'撤回',1:'新增',2:'依据改变'}[state as '0'|'1'|'2']??'未知变化')
    case 'R52':return '查询 '+subject+' · 读取范围或依赖变化'
    case 'R64':return '片段 '+subject+' · 主张 '+state
    case 'R35':return '接收端 '+subject+' · 读取映射字段'
  }
}
function Related({relation,id,...props}:Scope&{relation:Additional;id:string}){
  const page=useRows(props,relation,id)
  return <section aria-label={labels[relation]}>
    {page.rows.map(args=><div key={JSON.stringify(args)} className="workspace-line">
      <span>{reason(relation,args)}</span>
      <Evidence {...props} relation={relation} args={args}/>
    </div>)}
    {!page.rows.length&&page.cursor===null&&<Notice>未查到已登记的{labels[relation]}</Notice>}
    <More page={page} label={labels[relation]}/>
  </section>
}
function Consumers(props:Scope){
  const [text,edit]=useState('')
  const [field,choose]=useState('')
  return <Disclosure label="字段消费方">
    <form className="workspace-line" onSubmit={e=>{e.preventDefault();if(natural(text))choose(text)}}>
      <label>字段编号 <Input className="field" value={text} inputMode="numeric" maxLength={128}
        onChange={e=>{edit(e.target.value);choose('')}}/></label>
      <UiButton disabled={!natural(text)}>查询潜在消费者</UiButton>
    </form>
    {field&&<><p>发布内的字段映射，单独列出。</p><Related {...props} relation="R35" id={field}/></>}
  </Disclosure>
}

type Use={id:string;honey:Set<string>;contracts:string[][];conflict?:string[]
  removed?:string[];missing?:string[];advice?:string[]}
type Position={file:string;start:string;end:string;module?:string;mount?:string}
// The syntax dictionary names a mount, not the repository behind it. Only
// decode a canonical producer key matching this exact authorized byte range.
function mount(syntax:Props['syntax'],label:string,start:string,end:string){
  const hit=syntax?.(label)
  if(!hit||hit.start!==start||String(Number(start)+hit.length)!==end)return
  const [file,,site]=JSON.parse(label)
  if(JSON.parse(site)[3]!=='ref')return
  const [slot]=JSON.parse(file)
  return slot===null?'主仓挂载':'依赖槽 '+slot
}
function Uses({scope,service,change,symbol,symbolGrant,syntax}:Scope&Pick<Props,'symbol'|'symbolGrant'|'syntax'>&{change:string}){
  const key=[scope.workspace,scope.release,change]
  const direct=useWindow<Outputs['impact']['items'][number]>([...key,'impact'],async(cursor,signal)=>{
    const reply=await service.call('impact',{...scope,change,limit:20,...(cursor===undefined?{}:{cursor})},signal)
    if(!same(scope,reply)||reply.items.some(i=>!natural(i.old_use)||!digest(i.honey_id)))return bad()
    return reply
  },item=>JSON.stringify([item.old_use,item.honey_id]))
  const risks=useRows({scope,service},'R71',change)
  const conflicts=useRows({scope,service},'R84',change)
  const removed=useRows({scope,service},'R70',change)
  const advice=useRows({scope,service},'R83',change)
  const missing=useRows({scope,service},'R85',change)
  const baseline=useRows({scope,service},'R48',change)
  const target=baseline.rows[0]?.[1]
  const uses=new Map<string,Use>()
  function site(id:string){
    const entry:Use=uses.get(id)??{id,honey:new Set(),contracts:[]}
    uses.set(id,entry)
    return entry
  }
  for(const i of direct.rows)site(i.old_use).honey.add(i.honey_id)
  for(const row of risks.rows)site(row[3]).contracts.push(row)
  for(const row of conflicts.rows)site(row[1]).conflict=row
  for(const row of removed.rows)site(row[1]).removed=row
  for(const row of missing.rows)site(row[1]).missing=row
  for(const row of advice.rows)site(row[1]).advice=row
  const ids=JSON.stringify([...uses.keys()])
  const revoked=useRevoked(symbolGrant)
  const pin=usePinTarget()
  const focus=useReturnFocus('impact.direct')
  const cache=useMemo(()=>new Map<string,Position|null>(),
    [scope.workspace,scope.release,change,target,symbol,symbolGrant,revoked,syntax])
  const load=useMemo(()=>async(context:Release,signal:AbortSignal)=>{
    const positions=new Map<string,Position>()
    if(symbol&&symbolGrant&&!revoked&&baseline.cursor===null){
      for(const id of JSON.parse(ids) as string[]){
        if(signal.aborted||symbolGrant.aborted)throw new ServiceError('CANCELLED')
        const cached=cache.get(id)
        if(cached!==undefined){
          if(cached)positions.set(id,cached)
          continue
        }
        try{
          const reply=await symbol({...context,symbol:id},signal)
          if(signal.aborted||symbolGrant.aborted)throw new ServiceError('CANCELLED')
          if(reply.release!==context.release)return bad()
          const {file,start,end,bindings}=symbolLocation(reply.location)
          const relevant=bindings?.filter(b=>b.target===target&&b.kind==='reference')??[]
          const modules=new Set(relevant.map(b=>b.module))
          const position={file,start,end,mount:mount(syntax,reply.label,start,end),
            module:modules.size===1?relevant[0].module:undefined}
          positions.set(id,position)
          cache.set(id,position)
        }catch(e){
          if(!(e instanceof ServiceError&&(e.code==='BAD_QUERY'||e.code==='BAD_SOURCE')))throw e
          cache.set(id,null)
        }
      }
    }
    return {...context,positions}
  },[ids,symbol,symbolGrant,revoked,target,syntax,cache,baseline.cursor])
  const location=usePinned(scope,load)
  const groups=new Map<string,{repository:string;module:string;uses:{entry:Use;position?:Position}[]}>()
  for(const entry of uses.values()){
    const position=!revoked&&location.data?location.data.positions.get(entry.id):undefined
    const repository=position?.mount?position.mount+' · 仓库未知':'仓库未知'
    const module=position?.module?'模块 '+position.module:'模块未知'
    const key=JSON.stringify([repository,module])
    const group=groups.get(key)??{repository,module,uses:[] as {entry:Use;position?:Position}[]}
    group.uses.push({entry,position})
    groups.set(key,group)
  }
  const queries=[direct,risks,conflicts,baseline,removed,missing,advice]
  const denied=queries.find(q=>q.failure==='FORBIDDEN'||q.failure==='UNAUTHORIZED')
  if(denied?.failure)return <Feedback code={denied.failure}/>
  return <section aria-label="受影响的使用点">
    {baseline.rows.map(args=><div className="workspace-line" key={JSON.stringify(args)}>
      <span>基线 {args[1]} → 目标 {args[2]}</span>
      <Evidence scope={scope} service={service} relation="R48" args={args}/>
    </div>)}
    <More page={baseline} label="比较范围"/>
    {(direct.partial||queries.some(q=>q.failure)||baseline.cursor===null&&!target)&&<Notice>影响范围未知</Notice>}
    {uses.size>0?<p role="status">使用点 · 已载入 {uses.size}</p>:
      queries.every(q=>q.cursor===null)&&<Notice>未查到已登记的使用点</Notice>}
    {location.data===false&&<Feedback code={location.failure??'UNAVAILABLE'} retry={location.reload}/>}
    {[...groups].map(([key,group])=><div className="repository-row" key={key}>
      <h2>{group.repository} / {group.module} · {group.uses.length}</h2>
      {group.uses.map(({entry,position})=><Disclosure key={entry.id} label={<>原使用点 {entry.id} · 记录 {Number(entry.honey.size>0)+entry.contracts.length+
          [entry.conflict,entry.removed,entry.missing,entry.advice].filter(Boolean).length}</>}>
        {position&&<p>文件 {position.file} · 字节 {position.start}–{position.end}</p>}
        {target&&<UiButton onClick={()=>{
          pin('knowledge',entry.id,target)
          navigate({page:'knowledge',context:scope,selection:entry.id})
        }}>查看原绑定</UiButton>}
        {[...entry.honey].map(honey_id=><div className="workspace-line" key={honey_id}>
          <span>直接影响 · 迁移后失去原绑定</span>
          <AICitations {...focus(honey_id)} source={{...scope,honey_id,title:'变更 '+change+' · 原使用点 '+entry.id}}
            onOpen={()=>navigate({page:'honey',context:scope,selection:honey_id})}/>
        </div>)}
        {entry.contracts.map(args=><div className="workspace-line" key={JSON.stringify(args)}>
          <span>潜在影响 · 声明 {args[1]} → {args[2]} 契约不兼容</span>
          <Evidence scope={scope} service={service} relation="R71" args={args}/>
        </div>)}
        {entry.conflict&&<div className="workspace-line">
          <span>待复核 · 迁移意见冲突</span>
          <Evidence scope={scope} service={service} relation="R84" args={entry.conflict}/>
        </div>}
        {entry.removed&&<div className="workspace-line">
          <span>使用点已消失</span><Evidence scope={scope} service={service} relation="R70" args={entry.removed}/>
        </div>}
        {entry.missing&&<div className="workspace-line">
          <span>待复核 · 拆分后缺少正向意见</span>
          <Evidence scope={scope} service={service} relation="R85" args={entry.missing}/>
        </div>}
        {entry.advice&&<div className="workspace-line">
          <span>有逐点迁移意见</span><Evidence scope={scope} service={service} relation="R83" args={entry.advice}/>
        </div>}
        {baseline.rows[0]&&<PublishedMigration scope={scope} service={service} pair={baseline.rows[0]} usage={entry.id}/>}
      </Disclosure>)}
    </div>)}
    <div className="workspace-line">
      <More page={direct} label="直接影响"/><More page={risks} label="契约风险"/>
      <More page={conflicts} label="迁移冲突"/>
      <More page={removed} label="消失的使用点"/><More page={advice} label="迁移建议"/>
      <More page={missing} label="缺少意见的使用点"/>
    </div>
  </section>
}

export function PublishedImpact({service,context,selection,symbol,symbolGrant,syntax}:Props){
  const {workspace,release,changes}=context
  const scope={workspace,release}
  const valid=selection!==undefined&&changes.includes(selection)
  return <div className="workspace-content">
    {!changes.length?<Notice>暂无变更</Notice>:<>
      <div className="workspace-line">
        <Field label="变更集" value={valid?selection:''} onValueChange={nextValue=>
          navigate({page:'impact',context:scope,selection:nextValue||undefined})}>
          <Field.Option value="">选择变更</Field.Option>
          {changes.map(id=><Field.Option value={id} key={id}>变更 {id}</Field.Option>)}
        </Field>
        {valid&&<UiButton onClick={()=>navigate({page:'compare',context:scope,selection})}>查看变化来源</UiButton>}
      </div>
      {valid?<div key={JSON.stringify([workspace,release,selection])}>
        <Uses service={service} scope={scope} change={selection} symbol={symbol} symbolGrant={symbolGrant} syntax={syntax}/>
        <Review service={service} scope={scope} change={selection}/>
      </div>:selection&&<Notice>变更不可用</Notice>}
    </>}
    <Consumers key={JSON.stringify([workspace,release])} scope={scope} service={service}/>
  </div>
}

function Review({change,...props}:Scope&{change:string}){
  const [relation,choose]=useState<Additional>()
  return <>
    <div className="workspace-line">
      {(['R51','R52','R64'] as const).map(r=><UiButton key={r} aria-pressed={relation===r}
        onClick={()=>choose(relation===r?undefined:r)}>{labels[r]}</UiButton>)}
    </div>
    {relation&&<Related {...props} relation={relation} id={change}/>}
  </>
}
