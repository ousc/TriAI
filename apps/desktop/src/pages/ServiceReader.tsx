import {useId,useLayoutEffect,useMemo,useRef,useState,type ComponentProps,type ReactNode} from 'react'
import { ServiceError, type Context, type Inputs, type Outputs, type Service } from '../api/contracts'
import type { PageLoader } from '../api/requests'
import type { CallSource } from '../api/callSource'
import type { Management } from '../api/repositoryManagement'
import { symbolLocation } from '../api/publication'
import { usePinned } from './pinned'
import { positionHoney } from '../api/positionHoney'
import { useSlotSource } from '../api/slotSource'
import { positionSource } from '../api/positionSource'
import { nativeBridge } from '../api/native'
import { navigate, type Route } from '../navigation/routes'
import { Notice } from '../ui/Controls'
import { BrandScene } from '../ui/brand'
import { ResultAnnouncement } from '../ui/accessibility/Reading'
import { Feedback } from '../ui/feedback/Feedback'
import { HoneyPage, type HoneyHost } from './honey/HoneyPage'
import { useReadingFilter, usePageReturn, useReturnFocus } from './reading'
import {composing} from '../navigation/keyboard'
import { useWindow } from './useWindow'
import { pageOrder } from './index'
import { PublishedRelations } from './PublishedRelations'
import { ReadingPreferences } from './settings/SettingsPage'
import { ClientTemplates } from './integrations/IntegrationsPage'
import { ReleaseTitle } from './overview/Overview'
import AICitations from '../components/kokonutui/ai-citations'
import Loader from '../components/kokonutui/loader'
import {Activity, ArrowDown, ArrowUp, ChevronDown, ChevronUp, Droplet, FileCode2, FileSearch, GitBranch, MoveRight, RefreshCw, Search, X} from 'lucide-react'
import './ServiceReader.css'

// Only projections available on the read protocol. Never infer repositories,
// locations, indirect hops or document bindings from a ranked candidate.
export const readPages = pageOrder
const modes={exact:'精确',text:'词法',vector:'语义',hybrid:'混合'}
type Mode=Inputs['search']['mode']
type Props={service:Service; context:Context; route:Route;source?:CallSource
  symbol?:Management['symbol'];symbolGrant?:AbortSignal}
type Action=(name:'calls'|'references'|'trace'|'honey')=>ComponentProps<'button'>

// The syntax producer qualifies a local occurrence by file identity and blob.
// Recognize only its canonical wire keys. Other producers own their labels.
function tuple(raw:unknown,length:number):unknown[]|undefined{
  if(typeof raw!=='string'||!raw.startsWith('['))return
  const parts:unknown=JSON.parse(raw)
  if(Array.isArray(parts)&&parts.length===length&&JSON.stringify(parts)===raw)return parts
}
type SyntaxHit={label:string;start:string;length:number}
function syntaxLabel(label:string):SyntaxHit|undefined{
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
    if(kind)return {
      label:[slot===null?'主仓库':'依赖仓库',path,start+'–'+end,kind].join(' · '),
      start,length:Number(end)-Number(start),
    }
  }catch{
    // A label may be arbitrary text, or a Git path that cannot be decoded.
    return
  }
}
const entityNumber=(value:string)=>/^(0|[1-9][0-9]{0,127})$/.test(value)
function SymbolDetail({workspace,release,entity,read,grant}:{
  workspace:string;release:string;entity:string;read:NonNullable<Management['symbol']>;grant:AbortSignal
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
    </div>
  </div>
}

function SearchHit({id,row,mode,service,context,action}:{
  id:string;row:Outputs['search']['items'][number];mode:Mode;service:Service;context:Context;action:Action
}){
  const brief=mode!=='exact'&&mode===row.source&&row.kind==='occurrence'?syntaxLabel(row.label):undefined
  const scope={workspace:context.workspace,release:context.release}
  return <>
    <p id={id} className={brief?'reader-occurrence':undefined}>
      {[brief?.label??row.label+' · '+row.kind,row.entity,modes[row.source]].join(' · ')}
    </p>
    <button {...action('calls')} onClick={()=>navigate({page:'calls',context:scope,selection:row.entity})}><GitBranch aria-hidden/>查看调用</button>
    <button {...action('references')} onClick={()=>navigate({page:'knowledge',context:scope,selection:row.entity})}><FileSearch aria-hidden/>查找引用</button>
    {mode==='text'&&brief&&<PositionHoney service={service} context={context} entity={row.entity} action={action} hit={brief}/>}
  </>
}

type PositionResult=Awaited<ReturnType<typeof positionHoney>>
function PositionHoney({service,context,entity,action,hit}:{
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
    <button type="button" {...attributes} ref={node=>{
      trigger.current=node
      if(typeof ref==='function')ref(node)
    }} aria-expanded={open} aria-controls={open?panel:undefined} onClick={()=>open?close():void load()}>
      {open?<ChevronUp aria-hidden/>:<Droplet aria-hidden/>}{open?'收起位置蜜':'位置蜜'}
    </button>
    {open&&<div id={panel} role="region" aria-label={'位置蜜 · '+entity} className="reader-position">
      {state==='busy'?<>
        <Loader className="reader-loader" title="正在读取位置蜜…" size="sm"/>
        <button type="button" onClick={close}><X aria-hidden/>取消读取</button>
      </>:state==='failed'?<>
        <Notice tone="error">位置蜜不可用</Notice>
        <button type="button" onClick={()=>{trigger.current?.focus();void load()}}><RefreshCw aria-hidden/>重试</button>
      </>:<>
        <div role="status" aria-atomic="true">
          <p id={panel+'-title'}>{title}</p>
          <p className="reader-honey-id">{'蜜 '+state.honey_id}</p>
        </div>
        {citation(context,()=>({onClickCapture,onKeyDown:attributes.onKeyDown,'aria-describedby':panel+'-title'}),state.honey_id,title)}
        <PositionExcerpt key={JSON.stringify([state.honey_id,hit.start,hit.length])}
          context={context} hit={hit} subject={state} description={panel+'-title'}/>
      </>}
    </div>}
  </>
}

function PositionExcerpt({context,hit,subject,description}:{
  context:Context;hit:SyntaxHit;subject:PositionResult;description:string
}){
  const {workspace,release}=context
  const read=useMemo(()=>positionSource({workspace,release}),[workspace,release])
  const [state,show]=useState<'busy'|'failed'|'revoked'|'denied'|{text:string}>()
  const request=useRef<AbortController|null>(null)
  const trigger=useRef<HTMLButtonElement>(null)
  const panel=useId()
  function cancel(){
    const pending=request.current
    request.current=null
    pending?.abort()
  }
  useLayoutEffect(()=>{
    const bridge=nativeBridge()
    if(!read)return
    const retire=()=>{cancel();show('revoked')}
    if(!bridge){retire();return}
    const generation=bridge.generation
    let active=true
    function reset(){
      if(!active)return
      if(bridge!==nativeBridge()||generation!==bridge?.generation||workspace!==bridge?.workspace){retire();return}
      cancel()
      // A private pipe interruption invalidates bytes, never a denial.
      show(previous=>previous==='revoked'||previous==='denied'?previous:undefined)
    }
    const stops:(()=>void)[]=[]
    function dispose(){
      active=false
      cancel()
      window.removeEventListener('pagehide',retire)
      for(const stop of stops){
        try{stop()}catch{/* The window may already have retired its reader. */}
      }
    }
    try{
      const stop=bridge.subscribe(event=>{
        if(active&&(event!=='connected'||bridge!==nativeBridge()||generation!==bridge.generation))retire()
      })
      if(typeof stop!=='function'){retire();return dispose}
      stops.push(stop)
      if(bridge.subscribePositionReset!==undefined){
        const unsubscribe=bridge.subscribePositionReset(reset)
        if(typeof unsubscribe!=='function'){retire();return dispose}
        stops.push(unsubscribe)
      }
    }catch{retire();return dispose}
    window.addEventListener('pagehide',retire)
    return dispose
  },[read,workspace])
  if(!read||state==='revoked')return null
  if(state==='denied')return <Notice tone="error">原文不可用</Notice>
  function close(){
    cancel()
    show(undefined)
    trigger.current?.focus()
  }
  async function load(){
    if(!read||request.current)return
    const controller=new AbortController()
    request.current=controller
    show('busy')
    try{
      const {text,offset}=await read(subject,controller.signal)
      if(controller!==request.current)return
      // The syntax range is half-open in UTF-8 bytes, not UTF-16 code units.
      if(offset!==hit.start||new TextEncoder().encode(text).length!==hit.length)
        throw new ServiceError('BAD_SOURCE')
      show({text})
    }catch(error){
      if(controller!==request.current)return
      show(error instanceof ServiceError&&error.code==='FORBIDDEN'?'denied':'failed')
    }finally{
      if(controller===request.current)request.current=null
    }
  }
  const expanded=state!==undefined
  return <>
    <button type="button" ref={trigger} aria-describedby={description} aria-expanded={expanded}
      aria-controls={expanded?panel:undefined} onClick={()=>expanded?close():void load()}>
      {expanded?<ChevronUp aria-hidden/>:<FileCode2 aria-hidden/>}{expanded?'收起原文':'查看原文'}
    </button>
    {expanded&&(typeof state==='object'?
      <div className="reader-excerpt" id={panel} role="region" tabIndex={0} aria-label={'位置原文 · '+subject.entity}>
        <code>{state.text}</code>
      </div>:
      <div id={panel} className="reader-excerpt-actions">
        {state==='busy'?<>
          <Loader className="reader-loader" title="正在读取原文…" size="sm"/>
          <button type="button" onClick={close}><X aria-hidden/>取消读取</button>
        </>:<>
          <Notice tone="error">原文不可用</Notice>
          <button type="button" onClick={()=>{trigger.current?.focus();void load()}}><RefreshCw aria-hidden/>重试</button>
        </>}
      </div>)}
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
  scene?:ScenePage
  label:string;query:string[];load:PageLoader<T>;identify:(row:T)=>string
  children:(row:T,action:Action,description:string)=>ReactNode
}
function Results<T>(props:ResultProps<T>){
  return <ResultWindow key={JSON.stringify(props.query)} {...props}/>
}
function ResultWindow<T>({label,query,load,identify,children,scene}:ResultProps<T>) {
  const page=useWindow(query,load,identify)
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
      return <li className="workspace-line" key={row}>{children(item,action,description)}</li>
    })}</ul>}
    {page.partial && !page.failure && (page.unknown ? <Notice>覆盖范围未知</Notice> : <Feedback code="PARTIAL"/>)}
    {page.busy ? <div className="workspace-line reader-progress">
      <Notice>正在读取…</Notice>
      <Loader aria-hidden="true" className="reader-loader" title="" size="sm"/>
      <button onClick={page.cancel}><X aria-hidden/>取消读取</button>
    </div> : page.failure ? <Feedback code={page.failure} retry={page.more}/> :
      page.cursor ? <button onClick={page.more}><ChevronDown aria-hidden/>加载更多</button> :
      !page.rows.length && !page.partial && (scene?<ReaderScene page={scene} empty/>:<Feedback code="EMPTY"/>)}
  </>
}
const cursorArgs=(cursor?:string)=>cursor===undefined?{}:{cursor}
export function ServiceReader(props:Props) {
  // Moving to a different symbol on the same page does not remount App.
  const {page,selection}=props.route
  const symbol=page==='calls'||page==='knowledge'?selection:undefined
  return <PinnedReader key={JSON.stringify([page,symbol])} {...props}/>
}
function PinnedReader({service,context,route,source:repositorySource,symbol,symbolGrant}:Props) {
  const {workspace,release,targets,changes,rule_version}=context
  const slotSource=useSlotSource(context)
  const source=repositorySource??slotSource
  const honeyHost=useMemo<HoneyHost>(()=>({summaryOnly:true,source,async explain(request,signal){
    const {result,rule_version:version}=await service.call('explain',request,signal)
    if(result.view!=='summary'||version!==rule_version) throw new ServiceError('BAD_FRAME')
    return {workspace,release,...result,rule_version:version,scope:'发布 '+release,support:[],against:[],tables:[],premises:[]}
  }}),[service,source,workspace,release,rule_version])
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
  if (page==='settings') return <div className="aux">
    <ReadingPreferences/>
    <h2>连接</h2>
    <p>工作区 {workspace} · 发布 {release} · 规则 {context.rule_version}</p>
  </div>
  if (page==='integrations') {
    const bridge=nativeBridge()
    return <ClientTemplates desktopWorkspace={bridge?.desktopStore && bridge.workspace===workspace ? workspace : undefined}/>
  }
  if (page==='tasks'||page==='repositories'||page==='review'||page==='compare')
    return <PublishedRelations key={JSON.stringify([page,selection])} page={page} service={service} context={context} selection={selection}/>
  if (page==='overview') return <div className="workspace-content reader-release">
    <div className="reader-entry">
      <div>
        <ReleaseTitle>当前可查发布 · {release}</ReleaseTitle>
        <p>工作区 {workspace} · 规则 {context.rule_version}</p>
      </div>
      <button className="primary" onClick={()=>navigate({page:'search',context:scope})}><Search aria-hidden/>搜索代码</button>
    </div>
    <p>构建目标 · {targets.join('、')||'未登记'}</p>
    <p>快照 · {context.snapshots.join('、')||'未登记'}</p>
  </div>
  if (page==='search') return <>
    <form role="search" aria-label="代码检索" className="workspace-line reader-fields reader-search" onSubmit={e=>{e.preventDefault();setText(input.trim());setChosen(mode)}}>
      <label>检索内容<input type="search" className="field" value={input} onChange={e=>setInput(e.target.value)}/></label>
      <label>检索方式<select className="field" value={mode} onChange={e=>setMode(e.target.value as Mode)}>
        {Object.entries(modes).map(([id,label])=><option key={id} value={id}>{label}</option>)}
      </select></label>
      <button className="primary" disabled={!input.trim()}><Search aria-hidden/>{modes[mode]+'搜索'}</button>
    </form>
    {!text?<ReaderScene page="search"/>:<><h2>{modes[chosen]+'候选 · '+text}</h2>
      <Results<Outputs['search']['items'][number]> scene="search" label="检索候选" query={[...key,text,chosen]}
        load={(cursor,signal)=>service.call('search',{...scope,text,mode:chosen,...cursorArgs(cursor)},signal)}
        identify={row=>JSON.stringify([row.entity,row.kind])}>
        {(row,action,id)=><SearchHit id={id} row={row} mode={chosen} service={service} context={context} action={action}/>}
      </Results></>}
  </>
  if (page==='knowledge'||page==='calls') {
    if (!selection) return <>
      <ReaderScene page={page}>
        <button className="primary" onClick={()=>navigate({page:'search',context:scope})}><Search aria-hidden/>搜索实体</button>
      </ReaderScene>
      {page==='calls' && <Trace service={service} context={context}/>}
    </>
    const ready=targets.includes(target)
    return <>
      <h2>实体 {selection} · 发布 {release}</h2>
      {page==='knowledge'&&symbol&&symbolGrant&&!symbolGrant.aborted&&entityNumber(selection)&&
        route.context?.workspace===workspace&&route.context.release===release&&
        <SymbolDetail workspace={workspace} release={release} entity={selection} read={symbol} grant={symbolGrant}/>}
      <div className="workspace-line reader-fields">
        <label>构建目标<select className="field" value={target} onChange={e=>{choose(e.target.value);setLastTarget(e.target.value)}}>
          <option value="">{targets.length?'未选择':'未登记'}</option>
          {targets.map(id=><option key={id}>{id}</option>)}</select></label>
        {page==='knowledge' ? <button {...focus(selection)} onClick={()=>navigate({page:'calls',context:scope,selection})}><GitBranch aria-hidden/>查看调用</button> :
          <button aria-label={direction==='incoming'?'切换为下游调用':'切换为上游调用'} onClick={()=>{
            const next=direction==='incoming'?'outgoing':'incoming'
            setDirection(next);setLastDirection(next)
          }}>
            {direction==='incoming'?<ArrowDown aria-hidden/>:<ArrowUp aria-hidden/>}
            {direction==='incoming'?'下游调用':'上游调用'}</button>}
      </div>
      {!ready ? (target && <Notice>构建目标不可用</Notice>) : page==='knowledge' ?
        <Results<Outputs['references']['items'][number]> scene="knowledge" label="引用位置" query={[...key,target,selection]}
          load={(cursor,signal)=>service.call('references',{...scope,target,declaration:selection,...cursorArgs(cursor)},signal)}
          identify={row=>JSON.stringify([row.reference,row.honey_id])}>
          {(row,action,id)=><><p id={id}>引用 {row.reference}</p>
            {citation(context,action,row.honey_id,'引用 '+row.reference+' · 声明 '+selection)}</>}
        </Results> :
        <Results<Outputs['calls']['items'][number]> scene="calls" label={direction==='incoming'?'上游调用':'下游调用'} query={[...key,target,selection,direction]}
          load={async (cursor,signal)=>{
            const result=await service.call('calls',{...scope,target,symbol:selection,direction,scope:'direct',...cursorArgs(cursor)},signal)
            if(result.items.some(edge=>(direction==='incoming'?edge.callee:edge.caller)!==selection)) throw new ServiceError('BAD_FRAME')
            return result
          }} identify={row=>JSON.stringify([row.caller,row.callee,row.site,row.honey_id])}>
          {(row,action,id)=><><p id={id}>{row.caller+' → '+row.callee+(row.site?' '+row.site:'')}</p>
            <button {...action('trace')} disabled={row.caller===row.callee} onClick={()=>navigate({page:'calls',context:scope,
              selection:direction==='outgoing'?row.callee:row.caller})}><MoveRight aria-hidden/>继续追踪</button>
            {citation(context,action,row.honey_id,row.caller+' → '+row.callee+(row.site?' · 调用点 '+row.site:''))}</>}
        </Results>}
      {page==='calls' && <Trace service={service} context={context}/>}
    </>
  }
  if (page==='impact') return <>
    {changes.map(id=><button key={id} aria-pressed={selection===id}
      onClick={()=>navigate({page:'impact',context:scope,selection:id})}>变更 {id}</button>)}
    {!changes.length ? <ReaderScene page="impact" empty><Notice>暂无变更</Notice></ReaderScene> : selection && changes.includes(selection) ?
      <Results<Outputs['impact']['items'][number]> scene="impact" label="受影响的使用点" query={[...key,selection]}
        load={(cursor,signal)=>service.call('impact',{...scope,change:selection,...cursorArgs(cursor)},signal)}
        identify={row=>JSON.stringify([row.old_use,row.honey_id])}>
        {(row,action,id)=><><p id={id}>原使用点 {row.old_use}</p>
          {citation(context,action,row.honey_id,'变更 '+selection+' · 原使用点 '+row.old_use)}</>}
      </Results> : selection ? <Notice>变更不可用</Notice> : <ReaderScene page="impact"/>}
  </>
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
      <label>运行批次<input inputMode="numeric" className="field" value={run} onChange={e=>setRun(e.target.value)}/></label>
      <label>发送事件<input inputMode="numeric" className="field" value={send} onChange={e=>setSend(e.target.value)}/></label>
      <button disabled={!valid}><MoveRight aria-hidden/>追踪写入</button>
    </form>
    {query && <>
      {(run!==query.run||send!==query.send)&&<p>批次 {query.run} · 发送 {query.send}</p>}
      <Results<Outputs['trace']['items'][number]> label="写入记录" query={[workspace,release,'trace',query.run,query.send]}
        load={(cursor,signal)=>service.call('trace',{workspace,release,...query,...cursorArgs(cursor)},signal)}
        identify={row=>JSON.stringify([row.relation,row.object,row.write,row.honey_id])}>
        {(row,action,id)=><><p id={id}>{row.relation==='R81'?'写入链已观测':'双端已观测，链路缺失'} · 对象 {row.object} · 写入 {row.write}</p>
          {citation(context,action,row.honey_id,'批次 '+query.run+' · 发送 '+query.send+' · 写入 '+row.write)}</>}
      </Results>
    </>}
  </div>
}
