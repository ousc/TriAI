import {OpenArchitecture} from './architecture/OpenArchitecture'
import {useContext as useViewContext} from 'react'
import {DashboardContext} from '../ui/layout/WorkspaceViews'
import {activityOf} from '../api/activity'
import {ActivityFeed} from './overview/Activity'
import {WorkspaceHome} from './overview/WorkspaceHome'
import {Button as UiButton} from '../components/ui/Button'
import { Select } from '@/components/ui/Select'
import {Disclosure} from '../components/ui/Disclosure'
import { Input } from '../components/ui/Fields'
import {useEffect,useId,useLayoutEffect,useMemo,useRef,useState,type ComponentProps,type ReactNode} from 'react'
import { ServiceError, type Context, type Inputs, type Outputs, type Service } from '../api/contracts'
import type { PageLoader } from '../api/requests'
import type { CallSource } from '../api/callSource'
import type { Management } from '../api/repositoryManagement'
import { symbolLocation } from '../api/publication'
import { usePinned } from './pinned'
import { positionHoney } from '../api/positionHoney'
import { useSlotSource } from '../api/slotSource'
import { PositionExcerpt } from './honey/PositionExcerpt'
import { nativeBridge } from '../api/native'
import { navigate, type Route } from '../navigation/routes'
import { Notice } from '../ui/Controls'
import { BrandScene } from '../ui/brand'
import { ResultAnnouncement } from '../ui/accessibility/Reading'
import { Feedback } from '../ui/feedback/Feedback'
import { HoneyPage } from './honey/HoneyPage'
import { knowledge } from './honey/knowledge'
import { useReadingFilter, usePageReturn, useReturnFocus, usePinTarget } from './reading'
import { NativeSymbols } from './knowledge/NativeSymbols'
import { SourceSymbols } from './knowledge/SourceSymbols'
import { PublishedImpact } from './impact/PublishedImpact'
import { SearchWorkspace } from './search/SearchWorkspace'
import type { SearchRead } from './search/nativeSearch'
import {composing} from '../navigation/keyboard'
import { useWindow } from './useWindow'
import { CallBranchRow, type Ancestor, type DirectCall } from './calls/CallBranchRow'
import { DispatchInspector } from './calls/CallInspector'
import { pageOrder } from './index'
import { PublishedRelations } from './PublishedRelations'
import { RuntimeTimeline } from './calls/RuntimeTimeline'
import { CaptureWindows } from './calls/CoverageDetail'
import { tracePage, type TraceRow } from '../api/traceTimeline'
import { ReadingPreferences } from './settings/SettingsPage'
import { ClientTemplates } from './integrations/IntegrationsPage'
import AICitations from '../components/kokonutui/ai-citations'
import Loader from '../components/kokonutui/loader'
import {Activity, ArrowDown, ArrowUp, ChevronDown, ChevronUp, Droplet, FileSearch, GitBranch, MoveRight, RefreshCw, Search, X} from 'lucide-react'
import './ServiceReader.css'

// Only projections available on the read protocol. Never infer repositories,
// locations, indirect hops or document bindings from a ranked candidate.
export const readPages = pageOrder
const modes={exact:'精确',text:'词法',vector:'语义',hybrid:'混合'}
type Mode=Inputs['search']['mode']
type Props={remote?:boolean;overview?:import('./overview/Overview').ReadOverview;service:Service; context:Context; route:Route;source?:CallSource
  search?:SearchRead;repositories?:readonly string[]
  management?:Management;symbol?:Management['symbol'];symbolGrant?:AbortSignal}
type Action=(name:'calls'|'references'|'trace'|'honey')=>ComponentProps<'button'>

// The syntax producer qualifies a local occurrence by file identity and blob.
// Recognize only its canonical wire keys. Other producers own their labels.
function tuple(raw:unknown,length:number):unknown[]|undefined{
  if(typeof raw!=='string'||!raw.startsWith('['))return
  const parts:unknown=JSON.parse(raw)
  if(Array.isArray(parts)&&parts.length===length&&JSON.stringify(parts)===raw)return parts
}
type SyntaxHit={slot:string|null;path:string;digest:string;role:string;label:string;start:string;length:number}
export function syntaxLabel(label:string):SyntaxHit|undefined{
  if(label.length>20000)return
  try{
    const key=tuple(label,3)
    if(!key)return
    const file=tuple(key[0],2),blob=tuple(key[1],1),site=tuple(key[2],5)
    if(!file||!site||!blob||typeof blob[0]!=='string'||!/^[0-9a-f]{64}$/.test(blob[0]))return
    const [slot,bytes]=file
    if(slot!==null&&(typeof slot!=='string'||slot==='.'||slot==='..'||
      !/^[\p{L}\p{N}_.-]+$/u.test(slot)||new TextEncoder().encode(slot).length>128))return
    if(!Array.isArray(bytes)||!bytes.length||bytes.length>4096||
      !bytes.every(n=>Number.isInteger(n)&&n>=0&&n<=255))return
    const path=new TextDecoder('utf-8',{fatal:true,ignoreBOM:true}).decode(Uint8Array.from(bytes))
    if(!/\.(cj|ets)$/.test(path)||/[\\:\p{Cc}\p{Cf}\p{Zl}\p{Zp}]/u.test(path)||path.includes(' · ')||
      path.split('/').some(name=>!name||name==='.'||name==='..'||name.trim()!==name||
        new TextEncoder().encode(name).length>255))return
    const [local,start,end,role,ordinal]=site
    if(local!=='1'||ordinal!=='0'||typeof start!=='string'||typeof end!=='string'||
      !/^(0|[1-9]\d{0,7})$/.test(start)||!/^[1-9]\d{0,7}$/.test(end)||
      Number(start)>=Number(end)||Number(end)>64*1024*1024)return
    const kind=role==='decl'?'声明':role==='ref'?'引用':role==='call'?'调用':undefined
    if(kind&&typeof role==='string')return {
      path,slot,digest:blob[0],role,
      label:[slot===null?'主仓库':'依赖仓库',path,start+'–'+end,kind].join(' · '),
      start,length:Number(end)-Number(start),
    }
  }catch{
    // A label may be arbitrary text, or a Git path that cannot be decoded.
    return
  }
}
const entityNumber=(value:string)=>/^(0|[1-9][0-9]{0,127})$/.test(value)
function SymbolDetail({workspace,release,entity,read,grant,target}:{
  workspace:string;release:string;entity:string;read:NonNullable<Management['symbol']>;grant:AbortSignal
  target:string
}){
  const [retired,retire]=useState<AbortSignal>()
  useLayoutEffect(()=>{
    const clear=()=>retire(grant)
    grant.addEventListener('abort',clear,{once:true})
    return ()=>grant.removeEventListener('abort',clear)
  },[grant])
  const load=useMemo(()=>async(scope:{workspace:string;release:string},signal:AbortSignal)=>{
    if(grant.aborted)throw new ServiceError('FORBIDDEN')
    const row=await read({...scope,symbol:entity},signal)
    if(grant.aborted||signal.aborted)throw new ServiceError('CANCELLED')
    if(row.release!==scope.release||typeof row.label!=='string'||!row.label.trim()||
      typeof row.location!=='string')throw new ServiceError('BAD_FRAME')
    return {...scope,label:row.label,...symbolLocation(row.location)}
  },[read,entity,grant])
  const {data,failure,reload}=usePinned({workspace,release},load)
  if(grant.aborted||retired===grant)return null
  if(data===false){
    if(failure==='BAD_SOURCE'||failure==='BAD_QUERY')return <Notice>符号位置不可用</Notice>
    return <Feedback code={failure??'UNAVAILABLE'} retry={reload}/>
  }
  if(!data)return <Notice>正在读取符号…</Notice>
  return <div className="reader-position" role="region" aria-label="符号与位置">
    <div role="status" aria-atomic="true">
      <p><bdi>{syntaxLabel(data.label)?.label??data.label}</bdi></p>
      <p className="reader-honey-id">文件 {data.file} · 字节 {data.start}–{data.end}</p>
      {data.bindings?.filter(b=>b.target===target).map(binding=><div key={binding.scope}>
        <p>{binding.kind==='declaration'?'声明':'引用'} · 模块 {binding.module} · 作用域 {binding.scope}</p>
        {binding.signature&&<code className="reader-honey-id">{binding.signature}</code>}
      </div>)}
    </div>
  </div>
}

function ReferencePosition(props:ComponentProps<typeof SymbolDetail>){
  const [open,setOpen]=useState(false)
  return <Disclosure open={open} onOpenChange={setOpen} label={<>引用位置 · {props.entity}</>}>
    {open&&<SymbolDetail {...props}/>}
  </Disclosure>
}

function SearchHit({id,row,mode,service,context,action,remote}:{remote?:boolean;
  id:string;row:Outputs['search']['items'][number];mode:Mode;service:Service;context:Context;action:Action
}){
  const brief=mode!=='exact'&&mode===row.source&&row.kind==='occurrence'?syntaxLabel(row.label):undefined
  const scope={workspace:context.workspace,release:context.release}
  return <>
    <p id={id} className={brief?'reader-occurrence':undefined}>
      {[brief?.label??row.label+' · '+row.kind,row.entity,modes[row.source]].join(' · ')}
    </p>
    <UiButton {...action('calls')} onClick={()=>navigate({page:'calls',context:scope,selection:row.entity})}><GitBranch aria-hidden/>查看调用</UiButton>
    <UiButton {...action('references')} onClick={()=>navigate({page:'knowledge',context:scope,selection:row.entity})}><FileSearch aria-hidden/>查找引用</UiButton>
    {mode==='text'&&brief&&<PositionHoney remote={remote} service={service} context={context} entity={row.entity} action={action} hit={brief}/>}
  </>
}

type PositionResult=Awaited<ReturnType<typeof positionHoney>>
function PositionHoney({service,context,entity,action,hit,remote}:{remote?:boolean;
  service:Service;context:Context;entity:string;action:Action;hit:SyntaxHit
}){
  const panel=useId()
  const trigger=useRef<HTMLButtonElement>(null)
  const request=useRef<AbortController|null>(null)
  const [state,show]=useState<PositionResult|'busy'|'failed'>()
  const {workspace,release}=context
  // Returning from the full honey page restores the row, not a new read.
  const {ref,onClickCapture,...attributes}=action('honey')
  useLayoutEffect(()=>{
    show(undefined)
    return ()=>{
      request.current?.abort()
      request.current=null
    }
  },[service,workspace,release,entity])
  function close(){
    request.current?.abort()
    request.current=null
    show(undefined)
    trigger.current?.focus()
  }
  async function load(){
    if(request.current)return
    const controller=new AbortController()
    request.current=controller
    show('busy')
    try{
      const result=await positionHoney(service,{workspace,release},entity,controller.signal)
      if(request.current===controller)show(result)
    }catch{
      if(request.current===controller)show('failed')
    }finally{
      if(request.current===controller)request.current=null
    }
  }
  const open=state!==undefined
  const title=typeof state==='object'?('R04 · 文件 '+state.file+' · 位置 '+state.entity):''
  return <>
    <UiButton type="button" {...attributes} ref={node=>{
      trigger.current=node
      if(typeof ref==='function')ref(node)
    }} aria-expanded={open} aria-controls={open?panel:undefined} onClick={()=>open?close():void load()}>
      {open?<ChevronUp aria-hidden/>:<Droplet aria-hidden/>}{open?'收起位置蜜':'位置蜜'}
    </UiButton>
    {open&&<div id={panel} role="region" aria-label={'位置蜜 · '+entity} className="reader-position">
      {state==='busy'?<>
        <Loader className="reader-loader" title="正在读取位置蜜…" size="sm"/>
        <UiButton type="button" onClick={close}><X aria-hidden/>取消读取</UiButton>
      </>:state==='failed'?<>
        <Notice tone="error">位置蜜不可用</Notice>
        <UiButton type="button" onClick={()=>{trigger.current?.focus();void load()}}><RefreshCw aria-hidden/>重试</UiButton>
      </>:<>
        <div role="status" aria-atomic="true">
          <p id={panel+'-title'}>{title}</p>
          <p className="reader-honey-id">{'蜜 '+state.honey_id}</p>
        </div>
        {citation(context,()=>({onClickCapture,onKeyDown:attributes.onKeyDown,'aria-describedby':panel+'-title'}),state.honey_id,title)}
        {!remote&&<PositionExcerpt key={JSON.stringify([state.honey_id,hit.start,hit.length])}
          context={context} hit={hit} subject={state} description={panel+'-title'}/>}
      </>}
    </div>}
  </>
}

function citation({workspace,release}:Context, action:Action, honey_id:string, title:string) {
  return <AICitations {...action('honey')} source={{workspace,release,honey_id,title}}
    onOpen={source=>navigate({page:'honey',context:{workspace:source.workspace,release:source.release},
      selection:source.honey_id})}/>
}
const illustrations={search:'mark',knowledge:'honey',calls:'sync',impact:'sync',honey:'honey'} as const
type ScenePage=keyof typeof illustrations
function ReaderScene({page,empty=false,children}:{
  page:ScenePage;empty?:boolean;children?:ReactNode
}){
  return <div className="reader-scene" data-page={page} data-state={empty?'empty':'initial'}>
    <span className="reader-illustration" aria-hidden="true">
      <BrandScene variant={illustrations[page]} staticFrame/>
      {page==='search'&&<Search aria-hidden="true"/>}
    </span>
    {children??(empty&&<Feedback code="EMPTY"/>)}
  </div>
}
type ResultProps<T>={
  supplement?:(rows:readonly T[])=>ReactNode
  scene?:ScenePage
  label:string;query:string[];load:PageLoader<T>;identify:(row:T)=>string
  expanded?:ReadonlyMap<string,string>
  children:(row:T,action:Action,description:string,requestId:string)=>ReactNode
}
function Results<T>(props:ResultProps<T>){
  return <ResultWindow key={JSON.stringify(props.query)} {...props}/>
}
function ResultWindow<T>({label,query,load,identify,children,scene,expanded,supplement}:ResultProps<T>) {
  const page=useWindow(query,load,identify)
  // A returning deep link may need its ancestors from later pages.
  // Re-read only up to the previous expansion, without retaining cursors.
  useEffect(()=>{
    if(!expanded?.size||page.busy||page.failure||!page.cursor)return
    const seen=new Set(page.rows.map(identify))
    for(const [edge,limit] of expanded){
      if(!seen.has(edge)&&BigInt(page.requestId)<BigInt(limit)){
        void page.more()
        break
      }
    }
  },[page,expanded,identify])
  const prefix=useId()
  const actions=useRef(new Map<string,HTMLButtonElement>())
  const [selected,select]=useState<string>()
  const remember=usePageReturn(JSON.stringify(['reader',...query]),page,id=>{
    const target=actions.current.get(id)
    if(!target||target.disabled)return false
    select(id)
    target.focus()
    return true
  })
  return <>
    <ResultAnnouncement count={page.rows.length}/>
    {page.rows.length>0 && <ul className="reader-results" role="list" aria-label={label}>{page.rows.map((item,index)=>{
      const row=identify(item)
      const description=prefix+'-'+index
      const action:Action=name=>{
        // Several call sites can point to the same evidence. Restore the
        // action on this exact row, never the first matching honey handle.
        const id=JSON.stringify([row,name])
        return {
          ref:node=>{if(node)actions.current.set(id,node);else actions.current.delete(id)},
          'aria-describedby':description,'aria-current':selected===id?'true':undefined,
          onClickCapture:()=>{remember(id)},
          onKeyDown:event=>{
            if(composing(event.nativeEvent)&&(event.key==='Enter'||event.key===' '))event.preventDefault()
          },
        }
      }
      return <li className="workspace-line" key={row}>{children(item,action,description,page.requestId)}</li>
    })}</ul>}
    {supplement?.(page.rows)}
    {page.partial && !page.failure && (page.unknown ? <Notice>覆盖范围未知</Notice> : <Feedback code="PARTIAL"/>)}
    {page.busy ? <div className="workspace-line reader-progress">
      <Notice>正在读取…</Notice>
      <Loader aria-hidden="true" className="reader-loader" title="" size="sm"/>
      <UiButton onClick={page.cancel}><X aria-hidden/>取消读取</UiButton>
    </div> : page.failure ? <Feedback code={page.failure} retry={page.more}/> :
      page.cursor ? <UiButton onClick={page.more}><ChevronDown aria-hidden/>加载更多</UiButton> :
      !page.rows.length && !page.partial && (scene?<ReaderScene page={scene} empty/>:<Feedback code="EMPTY"/>)}
  </>
}
const cursorArgs=(cursor?:string)=>cursor===undefined?{}:{cursor}
const callKey=(row:DirectCall)=>JSON.stringify([row.caller,row.callee,row.site,row.honey_id])
type BranchProps=Pick<Props,'service'|'context'|'symbol'|'symbolGrant'>&{
  target:string;direction:Inputs['calls']['direction'];ancestors:Ancestor[];path:string[]
}
function CallBranch({service,context,target,direction,ancestors,path,symbol:readSymbol,symbolGrant}:BranchProps):ReactNode{
  const pinTarget=usePinTarget()
  const {workspace,release}=context
  const scope={workspace,release}
  const symbol=ancestors[ancestors.length-1].symbol
  const incoming=direction==='incoming'
  const label=incoming?'上游调用':'下游调用'
  const query=[workspace,release,'calls',target,path[0],direction,...path.slice(1)]
  const [expanded,update]=useReadingFilter('read.branches.'+JSON.stringify(query),new Map<string,string>())
  return <Results<DirectCall> scene={path.length===1?'calls':undefined}
    label={path.length===1?label:label+' · '+symbol} query={query} identify={callKey} expanded={expanded}
    load={async(cursor,signal)=>{
      const result=await service.call('calls',{...scope,target,symbol,direction,scope:'direct',...cursorArgs(cursor)},signal)
      if(result.workspace!==workspace||result.release!==release||
        result.items.some(edge=>(incoming?edge.callee:edge.caller)!==symbol))throw new ServiceError('BAD_FRAME')
      return result
    }}>
    {(row,action,id,requestId)=>{
      const edge=callKey(row)
      const next=incoming?row.caller:row.callee
      return <CallBranchRow row={row} description={id} ancestors={ancestors} next={next}
        expanded={expanded.has(edge)} toggle={()=>update(previous=>{
          const copy=new Map(previous)
          if(!copy.delete(edge))copy.set(edge,requestId)
          return copy
        })}
        trace={action('trace')} follow={()=>{
          pinTarget('calls',next,target)
          navigate({page:'calls',context:scope,selection:next})
        }}
        honey={<>
          {citation(context,action,row.honey_id,row.caller+' → '+row.callee+(row.site?' · 调用点 '+row.site:''))}
          <DispatchInspector context={scope} service={service} row={row} target={target} description={id}
            symbol={readSymbol} grant={symbolGrant}/>
        </>}>
        {anchor=><CallBranch service={service} context={context} direction={direction} target={target}
          symbol={readSymbol} symbolGrant={symbolGrant}
          path={[...path,edge]} ancestors={[...ancestors,{symbol:next,anchor}]}/>}
      </CallBranchRow>
    }}
  </Results>
}
export function ServiceReader(props:Props) {
  // Moving to a different symbol on the same page does not remount App.
  const {page,selection}=props.route
  const symbol=page==='calls'||page==='knowledge'?selection:undefined
  // Equal workspace and release IDs do not confer local desktop capabilities.
  if(props.remote)return <PinnedReader key={JSON.stringify(['ssh',page,symbol])} remote
    context={props.context} service={props.service} route={props.route}/>
  return <PinnedReader key={JSON.stringify([page,symbol])} {...props}/>
}
function PinnedReader({management,remote,overview,service,context,route,source:repositorySource,symbol,symbolGrant,search,repositories}:Props) {
  const {workspace,release,targets,rule_version}=context
  const dashboard=useViewContext(DashboardContext)
  const slotSource=useSlotSource(context,remote)
  const source=repositorySource??slotSource
  const honeyHost=useMemo(()=>({...knowledge(service,{workspace,release},rule_version,source),reading:context,remote}),
    [service,source,workspace,release,rule_version,context,remote])
  const scope={workspace,release}
  const {page,selection}=route
  const key=[workspace,release,page]
  const [text,setText]=useReadingFilter('read.query','')
  const [input,setInput]=useReadingFilter('read.input','')
  const [mode,setMode]=useReadingFilter<Mode>('read.mode','exact')
  const [chosen,setChosen]=useReadingFilter<Mode>('read.chosen','exact')
  const [lastTarget,setLastTarget]=useReadingFilter('read.target',targets.length===1?targets[0]:'')
  const [lastDirection,setLastDirection]=useReadingFilter<Inputs['calls']['direction']>('read.direction','outgoing')
  const [target,choose]=useReadingFilter('read.target.'+(page==='calls'||page==='knowledge'?page+'.'+selection:'default'),lastTarget)
  const [direction,setDirection]=useReadingFilter('read.direction.'+(page==='calls'?selection:'default'),lastDirection)
  const focus=useReturnFocus('read.'+page)
  const pinTarget=usePinTarget()
  const rootAnchor=useId()
  if (page==='settings') return <div className="aux">
    <ReadingPreferences/>
    <h2>连接</h2>
    <p>工作区 {workspace} · 发布 {release} · 规则 {context.rule_version}</p>
  </div>
  if (page==='integrations') {
    if(remote)return <Notice>远端连接仅支持查询</Notice>
    const bridge=nativeBridge()
    const desktop=bridge?.desktopStore && bridge.workspace===workspace ? bridge : undefined
    return <ClientTemplates service={service} desktopWorkspace={desktop?.workspace} release={release} bridge={desktop}/>
  }
  if(page==='repositories'&&repositories?.length)return <Disclosure label="版本与依赖" lazy>
    <PublishedRelations page={page} service={service} context={context} selection={selection}/>
  </Disclosure>
  if (page==='tasks'||page==='repositories'||page==='review'||page==='compare')
    return <PublishedRelations key={JSON.stringify([page,selection])} page={page} service={service} context={context} selection={selection}/>
  if (page==='overview') {
    const store=activityOf(service)
    if(remote)return <div className="home-atlas">
      <section className="home-panel">
        <div className="home-heading">
          <h2><bdi>{workspace}</bdi></h2>
          <UiButton onClick={()=>navigate({page:'search',context:scope})}><Search aria-hidden/>搜索代码</UiButton>
        </div>
        <div className="home-readiness">发布 {release} · {rule_version}</div>
        {import.meta.env.MODE==='web'&&<OpenArchitecture/>}
        <dl className="home-counts">
          <div><dt>快照</dt><dd>{context.snapshots.length}</dd></div>
          <div><dt>构建目标</dt><dd>{targets.length}</dd></div>
          <div><dt>变更基线</dt><dd>{context.changes.length}</dd></div>
        </dl>
      </section>
      {store&&<ActivityFeed store={store} release={release}/>}
    </div>
    const bridge=nativeBridge()
    return <div>
      <WorkspaceHome store={store} management={management} {...dashboard} overview={overview} ruleVersion={context.rule_version} scope={scope} release={release} repositories={repositories} bridge={bridge?.workspace===workspace?bridge:undefined}
        openRepos={selection=>navigate({page:'repositories',context:scope,selection})}
        openAgents={()=>navigate({page:'integrations',context:scope})}
        search={()=>navigate({page:'search',context:scope})}
        counts={[context.snapshots.length,targets.length,context.changes.length]}>
        {store&&<ActivityFeed store={store} release={release}/>}
      </WorkspaceHome>
      <div className="home-meta" hidden={!dashboard.stats}>
        <Disclosure label="当前版本">
          <p>当前可查发布 · {release}</p>
          <p>工作区 {workspace} · 规则 {context.rule_version}</p>
          <p>构建目标 · {targets.join('、')||'未登记'}</p>
          <p>快照 · {context.snapshots.join('、')||'未登记'}</p>
        </Disclosure>
      </div>
    </div>
  }
  if (page==='search') return <SearchWorkspace context={scope} read={search} repositories={repositories} grant={symbolGrant}>
    <form role="search" aria-label="代码检索" className="workspace-line reader-fields reader-search" onSubmit={e=>{e.preventDefault();setText(input.trim());setChosen(mode)}}>
      <label>检索内容<Input type="search" className="field" value={input} onChange={e=>setInput(e.target.value)}/></label>
      <label>检索方式<Select aria-label="检索方式" value={mode} onValueChange={nextValue=>setMode(nextValue as Mode)}>
        {Object.entries(modes).map(([id,label])=><Select.Option key={id} value={id}>{label}</Select.Option>)}
      </Select></label>
      <UiButton className="primary" disabled={!input.trim()}><Search aria-hidden/>{modes[mode]+'搜索'}</UiButton>
    </form>
    {!text?<ReaderScene page="search"/>:<><h2>{modes[chosen]+'候选 · '+text}</h2>
      <Results<Outputs['search']['items'][number]> scene="search" label="检索候选" query={[...key,text,chosen]}
        load={(cursor,signal)=>service.call('search',{...scope,text,mode:chosen,...cursorArgs(cursor)},signal)}
        identify={row=>JSON.stringify([row.entity,row.kind])}>
        {(row,action,id)=><SearchHit remote={remote} id={id} row={row} mode={chosen} service={service} context={context} action={action}/>}
      </Results></>}
  </SearchWorkspace>
  if (page==='knowledge'||page==='calls') {
    const ready=targets.includes(target)
    const selectTarget=<label>构建目标<Select aria-label="构建目标" value={target}
      onValueChange={nextValue=>{choose(nextValue);setLastTarget(nextValue)}}>
      <Select.Option value="">{targets.length?'未选择':'未登记'}</Select.Option>
      {targets.map(id=><Select.Option key={id}>{id}</Select.Option>)}</Select></label>
    if (!selection) return <>
      <ReaderScene page={page}>
        <UiButton className="primary" onClick={()=>navigate({page:'search',context:scope})}><Search aria-hidden/>搜索实体</UiButton>
      </ReaderScene>
      <SourceSymbols service={service} context={scope} target={target}/>
      {page==='knowledge'&&<>
        <div className="workspace-line reader-fields">{selectTarget}</div>
        {ready&&<NativeSymbols service={service} context={scope} target={target}
          symbol={symbol} grant={symbolGrant}/>}
      </>}
      {page==='calls' && <Trace service={service} context={context}/>}
    </>
    return <>
      <h2 id={rootAnchor} tabIndex={-1}>实体 {selection} · 发布 {release}</h2>
      {page==='knowledge'&&symbol&&symbolGrant&&!symbolGrant.aborted&&entityNumber(selection)&&
        route.context?.workspace===workspace&&route.context.release===release&&
        <SymbolDetail workspace={workspace} release={release} entity={selection} read={symbol} grant={symbolGrant} target={target}/>}
      <div className="workspace-line reader-fields">
        {selectTarget}
        {page==='knowledge' ? <UiButton {...focus(selection)} onClick={()=>{
          pinTarget('calls',selection,target)
          navigate({page:'calls',context:scope,selection})
        }}><GitBranch aria-hidden/>查看调用</UiButton> :
          <UiButton aria-label={direction==='incoming'?'切换为下游调用':'切换为上游调用'} onClick={()=>{
            const next=direction==='incoming'?'outgoing':'incoming'
            setDirection(next);setLastDirection(next)
          }}>
            {direction==='incoming'?<ArrowDown aria-hidden/>:<ArrowUp aria-hidden/>}
            {direction==='incoming'?'下游调用':'上游调用'}</UiButton>}
      </div>
      {entityNumber(selection)&&<SourceSymbols service={service} context={scope} entity={selection} target={target}/>}
      {ready&&page==='knowledge'&&<NativeSymbols service={service} context={scope} target={target}
        selection={selection} symbol={symbol} grant={symbolGrant}/>}
      {!ready ? (target && <Notice>构建目标不可用</Notice>) : page==='knowledge' ?
        <Results<Outputs['references']['items'][number]> scene="knowledge" label="引用位置" query={[...key,target,selection]}
          load={(cursor,signal)=>service.call('references',{...scope,target,declaration:selection,...cursorArgs(cursor)},signal)}
          identify={row=>JSON.stringify([row.reference,row.honey_id])}>
          {(row,action,id)=><><p id={id}>引用 {row.reference}</p>
            {symbol&&symbolGrant&&!symbolGrant.aborted&&entityNumber(row.reference)&&
              <ReferencePosition workspace={workspace} release={release} entity={row.reference}
                read={symbol} grant={symbolGrant} target={target}/>}
            <UiButton {...action('references')} onClick={()=>{
              pinTarget('knowledge',row.reference,target)
              navigate({page:'knowledge',context:scope,selection:row.reference})
            }}><FileSearch aria-hidden/>查看绑定</UiButton>
            {citation(context,action,row.honey_id,'引用 '+row.reference+' · 声明 '+selection)}</>}
        </Results> :
        <CallBranch key={JSON.stringify([...key,target,selection,direction])} context={context}
          symbol={symbol} symbolGrant={symbolGrant}
          service={service} direction={direction} target={target} path={[selection]}
          ancestors={[{symbol:selection,anchor:rootAnchor}]}/>}
      {page==='calls' && <Trace service={service} context={context}/>}
    </>
  }
  if (page==='impact') return <PublishedImpact context={context} service={service}
    selection={selection} symbol={symbol} symbolGrant={symbolGrant} syntax={syntaxLabel}/>
  if (page==='honey') {
    const honey=<HoneyPage context={scope} host={honeyHost} subject={selection?{honey_id:selection}:undefined}/>
    return selection?honey:<ReaderScene page="honey">{honey}</ReaderScene>
  }
  return <Notice>页面不可用</Notice>
}

function Trace({context,service}:Pick<Props,'service'|'context'>) {
  const [run,setRun]=useReadingFilter('trace.run','')
  const [send,setSend]=useReadingFilter('trace.send','')
  const [query,submit]=useReadingFilter<{run:string;send:string}|null>('trace.query',null)
  const {workspace,release}=context
  const valid=[run,send].every(id=>/^(0|[1-9][0-9]*)$/.test(id))
  return <div className="aux reader-trace">
    <h2><Activity aria-hidden/>运行事件</h2>
    <form className="workspace-line reader-fields" onSubmit={e=>{e.preventDefault();if(valid) submit({run,send})}}>
      <label>运行批次<Input inputMode="numeric" className="field" value={run} onChange={e=>setRun(e.target.value)}/></label>
      <label>发送事件<Input inputMode="numeric" className="field" value={send} onChange={e=>setSend(e.target.value)}/></label>
      <UiButton disabled={!valid}><MoveRight aria-hidden/>追踪写入</UiButton>
    </form>
    {query && <>
      {(run!==query.run||send!==query.send)&&<p>批次 {query.run} · 发送 {query.send}</p>}
      <Results<TraceRow> label="写入记录" query={[workspace,release,'trace',query.run,query.send]}
        supplement={rows=><RuntimeTimeline context={context} rows={rows}/>}
        load={async(cursor,signal)=>tracePage(await service.call('trace',{workspace,release,...query,...cursorArgs(cursor)},signal))}
        identify={row=>'windows' in row?'coverage':JSON.stringify([row.relation,row.object,row.write,row.honey_id])}>
        {(row,action,id)=>'windows' in row?<CaptureWindows capture={row}/>:<><p id={id}>{row.relation==='R81'?'写入链已观测':'双端已观测，链路缺失'} · 对象 {row.object} · 写入 {row.write}</p>
          {citation(context,action,row.honey_id,'批次 '+query.run+' · 发送 '+query.send+' · 写入 '+row.write)}</>}
      </Results>
    </>}
  </div>
}
