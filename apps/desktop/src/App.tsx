import {ClauseAutomation} from './pages/assistant/ClauseAutomation'
import {nativePullActions} from './pages/repositories/pullImport'
import {WindowControls} from './ui/layout/WindowControls'
import {parseRoute as parseViewRoute} from './navigation/routes'
import {PreviewShell} from './ui/layout/PreviewShell'
import {DashboardContext,useViews,destination} from './ui/layout/WorkspaceViews'
import {CatalogContext} from './pages/repositories/PublishedCatalog'
import {useUnread} from './pages/tasks/Inbox'
import {DesktopApproval} from './pages/assistant/desktopTools'
import {GitPullRequest} from 'lucide-react'
import {Chat} from './pages/assistant/Chat'
import {AssistantSession} from './pages/assistant/Ask'
import {Requests} from './pages/pulls/Requests'
import {useRemote,LeaveRemote} from './pages/settings/Remote'
import MorphicNavbar from '@/components/kokonutui/morphic-navbar'
import QueryApproval from './components/kokonutui/ai-tool-approval'
import {IndexBar} from './pages/tasks/IndexBar'
import {Button as UiButton} from './components/ui/Button'
import Loader from '@/components/kokonutui/loader'
import ActionSearchBar from '@/components/kokonutui/action-search-bar'
import {createPortal} from 'react-dom'
import { ServiceError, type Service, type ErrorCode } from './api/contracts'
import { PageBoundary } from './ui/error-boundary/PageBoundary'
import { Feedback } from './ui/feedback/Feedback'
import { Announcement } from './ui/accessibility/Reading'
import { ReadingScope,useWorkspaceLink } from './pages/reading'
import { enabledPages } from './pages'
import {ChangeLinks} from './pages/ReadingLinks'
import { readPages, ServiceReader } from './pages/ServiceReader'
import { nativeBridge, nativeSession } from './api/native'
import { ManagedRepositories } from './pages/repositories/ManagedRepositories'
import { ManagedTasks } from './pages/tasks/ManagedTasks'
import type { Context as ReadContext } from './api/contracts'
import { Overview, Unpublished, type ReadOverview } from './pages/overview/Overview'
import { DelphiStory } from './ui/brand/DelphiStory'
import { Setup,type SetupActivity } from './pages/repositories/Setup'
import { setupPicker,extensionPicker,type SetupPicker } from './api/setup'
import { StartWorkspace } from './pages/overview/StartWorkspace'
import { RepositoryList, type RepositoryHost } from './pages/repositories/RepositoryList'
import { BindingEditor, type BindingHost } from './pages/repositories/BindingEditor'
import { ReleasePicker, type HistoryHost } from './pages/versions/ReleasePicker'
import { SymbolReader, type ReadKnowledge } from './pages/knowledge/SymbolReader'
import { SearchPage, type SearchHost } from './pages/search/SearchPage'
import { auxiliaryPage, type AuxiliaryHost } from './pages/auxiliary'
import { CallHierarchy, type CallHost } from './pages/calls/CallHierarchy'
import { ComparePage, type CompareHost } from './pages/compare/ComparePage'
import { NativeCompare } from './pages/compare/NativeCompare'
import { NativeReview } from './pages/review/NativeReview'
import { ImpactPage, type ImpactHost } from './pages/impact/ImpactPage'
import { ReadingPreferences, useReadingPreferences } from './pages/settings/SettingsPage'
import { NativeSettings } from './pages/settings/NativeSettings'
import { ClientTemplates } from './pages/integrations/IntegrationsPage'
import { useEffect, useLayoutEffect, useMemo, useRef, useState, useSyncExternalStore, type ReactNode } from 'react'
import {
  Activity, ArrowLeft, ArrowRight, BookOpen, ClipboardCheck, Droplet, FolderGit2, GitCompare,
  Hexagon, LayoutDashboard, ListChecks, ListTree, Plug, Search, Settings2,
} from 'lucide-react'
import { navigate, pages, useRoute, type Context, type Route } from './navigation/routes'
import { composing } from './navigation/keyboard'
import { Notice } from './ui/Controls'

type Props = {
  onAdd?:()=>void
  native?: ReturnType<typeof nativeSession>
  // Replace generation whenever the host revokes or replaces a workspace grant.
  workspaceHost?: AuxiliaryHost & {
    workspace:string; generation:string; overview:ReadOverview; repositories:RepositoryHost
    history?:HistoryHost; bindings?:BindingHost; knowledge?:ReadKnowledge; search?:SearchHost
    calls?:CallHost; impact?:ImpactHost; compare?:CompareHost
    publishInitial?:(signal:AbortSignal)=>Promise<Context>
  }
  // The host must resolve the exact requested context or return an error.
  resolve?: (pinned: Context | undefined, signal: AbortSignal) => Promise<Context>
  renderPage?: (route: Route & { context: Context }) => ReactNode
}

function Repositories({host,selection,unpublished}: {host:NonNullable<Props['workspaceHost']>; selection?:string; unpublished?:boolean}) {
  const [catalogRevision, reloadCatalog] = useState(0)
  const [publishing,setPublishing]=useState(false)
  const [failure,setFailure]=useState<ErrorCode>()
  const current=useRef<AbortController|null>(null)
  useEffect(()=>()=>current.current?.abort(),[])
  async function publish() {
    if (!host.publishInitial || current.current) return
    const request=new AbortController()
    current.current=request
    setPublishing(true)
    setFailure(undefined)
    try {
      const context=await host.publishInitial(request.signal)
      if (request.signal.aborted || host.grant?.aborted) return
      if (context.workspace!==host.workspace || !context.release) throw new ServiceError('BAD_FRAME')
      navigate({page:'overview',context})
    } catch(error) {
      if (!request.signal.aborted) setFailure(error instanceof ServiceError ? error.code : 'UNAVAILABLE')
    } finally {
      current.current=null
      if (!request.signal.aborted) setPublishing(false)
    }
  }
  return <>
    <RepositoryList key={catalogRevision} workspace={host.workspace} host={host.repositories} selection={selection}/>
    {host.bindings && <BindingEditor workspace={host.workspace} host={host.bindings}
      onSave={() => reloadCatalog(n => n+1)}/>}
    {failure && <Feedback code={failure}/>}
    {unpublished && host.publishInitial && failure!=='FORBIDDEN' && failure!=='UNAUTHORIZED' &&
      <UiButton className="primary" disabled={publishing} onClick={publish}>
        {publishing?'构建中…':'构建首个发布'}
      </UiButton>}
  </>
}

type VerifiedContext = {current:ReadContext|undefined}
function BoundPage({ onAdd,route, resolve, renderPage, workspaceHost, native,confirmed,commandSlot,verified }: Props & {
  route: Route;confirmed:{current:number};commandSlot:HTMLDivElement|null;verified:VerifiedContext
}) {
  const [attempt, retry] = useState(0)
  const [recovery,setRecovery]=useState('')
  const [result, setResult] = useState<Context | ErrorCode | null | false>(null)
  const workspace = route.context?.workspace
  const release = route.context?.release
  const link=useWorkspaceLink()
  // Management can be revoked independently of the read-only window.
  // Retire its history and overview immediately without dropping the reader.
  const retired=useRevoked(native?.management?.grant)
  const publications=!retired&&native?.management?.workspace===native?.workspace
    &&workspace===native?.workspace ? native?.management : undefined
  useEffect(() => {
    if (!resolve) return
    if (workspace && ((workspaceHost && workspaceHost.workspace!==workspace) || (native && native.workspace!==workspace))) {
      setResult('FORBIDDEN')
      return
    }
    const controller = new AbortController()
    const pinned = workspace && release ? { workspace, release } : undefined
    async function load() {
      try {
        const value = await resolve!(pinned, controller.signal)
        if (controller.signal.aborted || workspaceHost?.grant?.aborted || native?.grant.aborted) return
        if (!value.workspace || !value.release || (workspaceHost && value.workspace !== workspaceHost.workspace) || (pinned &&
          (pinned.workspace !== value.workspace || pinned.release !== value.release))) {
          setResult('BAD_FRAME')
          return
        }
        if (!pinned) {
          navigate({page: route.page, context: value}, true)
          return
        }
        if(native){
          // A transport reconnect alone says nothing about the pinned release.
          // Confirm it first and announce once per recovered connection.
          const epoch=native.epoch()
          if(epoch>confirmed.current)setRecovery('连接已恢复，已核对当前发布。')
          else if(attempt)setRecovery('重试成功，已核对当前发布。')
          confirmed.current=epoch
        }
        setResult(native ? value : {workspace: value.workspace, release: value.release})
      } catch (error) {
        if (controller.signal.aborted) return
        if (!pinned && (workspaceHost||native) && error instanceof ServiceError && error.code === 'NO_RELEASE') {
          setResult(false)
          return
        }
        setResult(error instanceof ServiceError ? error.code : 'UNAVAILABLE')
      }
    }
    void load()
    return () => controller.abort()
  }, [workspace, release, route.page, resolve, attempt, workspaceHost,native,confirmed])
  useLayoutEffect(()=>{
    if (!native || !result || typeof result!=='object') return
    verified.current=result as ReadContext
    return ()=>{verified.current=undefined}
  },[native,result,verified])
  if (!resolve) return <Feedback code="UNAVAILABLE"/>
  const owner=native??workspaceHost
  const commands=owner && commandSlot && (result===false || (result && typeof result==='object'))
    ? createPortal(<ActionSearchBar key={route.selection}
        available={workspaceHost?enabledPages(workspaceHost):readPages}
        pageLink={native&&result?item=>link(route,item,verified.current):undefined}
        current={route} workspace={owner.workspace} context={result||undefined}
        service={native?.service} grant={owner.grant}
        management={native?.management}/>,commandSlot)
    : null
  if (result === false && !workspaceHost) {
    const check=()=>{setResult(null);retry(n=>n+1)}
    if (route.page==='overview') return <>{commands}<Unpublished onCheck={check}/></>
    return <>
    {commands}
    <Notice>尚未发布首个版本</Notice>
    {route.page==='settings' && (native?<NativeSettings session={native}/>:<div className="aux"><ReadingPreferences/></div>)}
    {route.page==='integrations' && <ClientTemplates workspaceUI/>}
    {route.page==='repositories' && native && <ManagedRepositories onAdd={onAdd} workspace={native.workspace} management={native.management}/>}
    {route.page==='tasks' && native && <ManagedTasks workspace={native.workspace} service={native.service} management={native.management}/>}
    <UiButton onClick={check}>检查首个发布</UiButton>
    </>
  }
  if (result === false && workspaceHost) {
    return <>{commands}{route.page==='repositories'?<Repositories host={workspaceHost} unpublished/>:
      route.page==='overview'?<Unpublished/>:<Notice>尚未发布首个版本</Notice>}</>
  }
  const historyHost=native?publications?.history:workspaceHost?.workspace===workspace?workspaceHost?.history:undefined
  const history = historyHost && route.context &&
    <ReleasePicker host={historyHost} route={{...route,context:route.context}} lazy={!!native}
      unavailable={result==='NO_RELEASE'}/>
  if (typeof result === 'string') return <>
    {result === 'NO_RELEASE' && history}
    <Feedback code={result} retry={() => {setResult(null);retry(attempt + 1)}}/>
    {result==='FORBIDDEN'&&native&&workspace&&workspace!==native.workspace&&
      <UiButton onClick={()=>navigate({page:'overview'},true)}>返回已授权工作区</UiButton>}
  </>
  if (!result&&native&&route.page==='overview')return null
  if (!result) return native?<div className="work-pending" role="status" aria-label="正在核对工作区…"><i/><i/><i/></div>:<Loader title="正在核对工作区…" size="sm"/>
  if (native) return <>
    {commands}
    {recovery&&<Announcement text={recovery}/>}
    {route.page!=='repositories'&&history}
    {['compare','impact','review'].includes(route.page)&&
      <ChangeLinks context={result as ReadContext} page={route.page} selection={route.selection}/>}
    {route.page==='review'&&!publications?.reviewQueue&&<Notice>仅可查询发布记录 · 未获审核队列授权</Notice>}
    {route.page==='compare'&&(!publications?.compare||!publications.history)&&
      <Notice>仅可查询发布内变更 · 未获跨发布比较授权</Notice>}
    {route.page==='repositories' && <ManagedRepositories onAdd={onAdd} selection={route.selection} workspace={result.workspace} release={result.release} management={native.management}/>}
    {route.page==='tasks' && <ManagedTasks workspace={result.workspace} release={result.release} service={native.service} management={native.management}/>}
    {route.page==='review'&&publications?.reviewQueue&&
      <NativeReview key={JSON.stringify([result.workspace,result.release])}
        context={{workspace:result.workspace,release:result.release}} management={publications}/>}
    {route.page==='compare'&&publications?.compare&&publications.history&&
      <NativeCompare key={JSON.stringify([result.workspace,result.release])}
        context={{workspace:result.workspace,release:result.release}} management={publications} service={native.service}/>}
    {route.page==='settings'&&!(native.remote&&import.meta.env.MODE==='web')?<NativeSettings session={native} context={result as ReadContext}/>:route.page==='repositories'&&!native.remote?null:<ServiceReader remote={native.remote} service={native.service} context={result as ReadContext} route={route}
      overview={publications?.overview} search={publications?.search} repositories={publications?.repositories}
      management={native.management} symbol={publications?.symbol} symbolGrant={publications?.grant} source={native.management?.source}/>}
  </>
  return <>{commands}{history}<ResolvedPage result={result} route={route} workspaceHost={workspaceHost} renderPage={renderPage}/></>
}

function ResolvedPage({result,route,workspaceHost,renderPage}:Props & {result:Context;route:Route}) {
  if (workspaceHost) {
    if (result.workspace !== workspaceHost.workspace) return <Notice tone="error">工作区授权不匹配。</Notice>
    if (route.page === 'overview') return <Overview context={result} read={workspaceHost.overview} />
    if (route.page === 'repositories') return <Repositories host={workspaceHost} selection={route.selection} />
    if (route.page === 'knowledge' && workspaceHost.knowledge) return <SymbolReader context={result}
      read={workspaceHost.knowledge} selection={route.selection}/>
    if (route.page === 'search' && workspaceHost.search) return <SearchPage context={result} host={workspaceHost.search}/>
    if (route.page === 'calls' && workspaceHost.calls) return <CallHierarchy key={route.selection}
      context={result} host={workspaceHost.calls} selection={route.selection}/>
    if (route.page === 'impact' && workspaceHost.impact) return <ImpactPage key={route.selection}
      context={result} host={workspaceHost.impact} selection={route.selection}/>
    if (route.page === 'compare' && workspaceHost.compare) return <ComparePage context={result} host={workspaceHost.compare}/>
  }
  const page = {...route,context:result}
  return renderPage ? renderPage(page) : (workspaceHost && auxiliaryPage(workspaceHost,page))
    ?? <Notice>页面不可用。</Notice>
}

export function useRevoked(grant?:AbortSignal) {
  return useSyncExternalStore(listener => {
    grant?.addEventListener('abort',listener)
    return () => grant?.removeEventListener('abort',listener)
  }, () => Boolean(grant?.aborted))
}

const pageIcons={
  overview:LayoutDashboard, pulls:GitPullRequest, repositories:FolderGit2, knowledge:BookOpen, search:Search,
  calls:ListTree, impact:Activity, compare:GitCompare, honey:Droplet, review:ClipboardCheck,
  integrations:Plug, tasks:ListChecks, settings:Settings2,
}

function WorkspaceNavigation({route,available,verified,native}:{
  route:Route;available:readonly Route['page'][];verified:VerifiedContext;native:Props['native']
}) {
  const rail=useRef<HTMLDivElement>(null)
  const link=useWorkspaceLink()
  useEffect(()=>{
    const container=rail.current
    const active=container?.querySelector<HTMLElement>('[aria-current="page"]')
    if(!container||!active)return
    // Keep deep links visible without scrolling the document or moving focus.
    const reveal=()=>{
      const row=active.getBoundingClientRect()
      const area=container.getBoundingClientRect()
      if(row.left<area.left||row.right>area.right)
        container.scrollLeft=active.offsetLeft-(container.clientWidth-active.offsetWidth)/2
      if(row.top<area.top||row.bottom>area.bottom)
        container.scrollTop=active.offsetTop-(container.clientHeight-active.offsetHeight)/2
    }
    reveal()
    window.addEventListener('resize',reveal)
    return ()=>window.removeEventListener('resize',reveal)
  },[route.page,available])
  if(native){
    const current=['calls','knowledge','impact','honey'].includes(route.page)?'search':
      ['compare','review'].includes(route.page)?'overview':route.page==='tasks'?'repositories':route.page
    const items=available.filter(page=>(native.remote?['overview','search','settings']:['overview','repositories','pulls','search','integrations','settings']).includes(page))
    return <MorphicNavbar current={current} items={items.map(page=>({
      id:page,name:page==='integrations'?'Agent 接入':pages[page],icon:pageIcons[page],
      select:()=>navigate(link(route,page,native.status()==='connected'?verified.current:undefined)),
    }))}/>
  }
  return <div ref={rail} role="navigation" aria-label="工作区功能" className="page-nav" onKeyDown={event=>{
    if(event.defaultPrevented||event.altKey||event.ctrlKey||event.metaKey||event.shiftKey||composing(event.nativeEvent))return
    const items=Array.from(event.currentTarget.querySelectorAll<HTMLButtonElement>('[data-workspace-page]'))
    const index=items.findIndex(item=>item===event.target)
    if(index<0)return
    let next:number
    switch(event.key){
      case 'Home': next=0;break
      case 'End': next=items.length-1;break
      case 'ArrowUp': case 'ArrowLeft': next=(index+items.length-1)%items.length;break
      case 'ArrowDown': case 'ArrowRight': next=(index+1)%items.length;break
      default:return
    }
    event.preventDefault()
    event.stopPropagation()
    items[next]?.focus()
  }}>
    {available.map(page=>{
      const Icon=pageIcons[page]
      return <UiButton type="button" key={page} data-workspace-page={page}
        aria-current={page===route.page?'page':undefined}
        onClick={()=>navigate(link(route,page))}>
        <Icon aria-hidden="true"/>{pages[page]}</UiButton>
    })}
  </div>
}

export function App(props: Props & {service?: Service}) {
  useReadingPreferences()
  return <Workspace {...props}/>
}

function Workspace({service, ...props}: Props & {service?: Service}) {
  const host = props.workspaceHost
  const native=props.native
  const [activity,setActivity]=useState<SetupActivity>()

  const availablePicker=useMemo(()=>native&&!native.remote?extensionPicker():undefined,[native])
  const extension=availablePicker

  const epoch=useSyncExternalStore(native?.subscribe??noSubscription,native?.epoch??initialEpoch)
  const resolve = useMemo<Props['resolve']>(() => {
    if(native){
      // Reuse only an immutable, pinned context within this live connection.
      let pin:ReadContext|undefined
      return async (context,signal)=>{
        if(pin&&context&&pin.workspace===context.workspace&&pin.release===context.release&&
           native.status()==='connected'&&native.epoch()===epoch&&!native.grant.aborted)return pin
        await Promise.resolve()
        signal.throwIfAborted()
        const value=await native.service.call('context',context??{workspace:native.workspace},signal)
        if(!signal.aborted&&value.workspace===native.workspace&&value.release&&
          (!context||context.release===value.release)&&native.epoch()===epoch)pin=value
        return value
      }
    }
    return service
    ? (context, signal) => service.call('context', context ?? (host ? {workspace: host.workspace} : {}), signal)
    : props.resolve
  },[service,props.resolve,host,native,epoch])
  const route = useRoute()
  const local=!!native&&!native.remote
  const webReader=native?.remote && import.meta.env.MODE==='web'
  const unread=useUnread()
  const link=useWorkspaceLink()
  const v=useViews(local&&!location.hash?'chat':route?.page??'overview',page=>{
    if(route&&local)navigate(link(route,page,native?.status()==='connected'?verified.current:undefined))
  })
  const add=availablePicker?v.openAdd:undefined
  useLayoutEffect(()=>{
    if(!local)return
    const changed=()=>v.set(parseViewRoute(location.hash)?.page??'overview')
    const events=['triai:navigate','popstate','hashchange']
    events.forEach(e=>window.addEventListener(e,changed))
    return ()=>events.forEach(e=>window.removeEventListener(e,changed))
  },[local,v.set])
  const view=route&&destination(v.current)===route.page?v.current:route?.page??'overview'
  const revoked=useRevoked(native?.grant??host?.grant)
  const status=native?.status()
  const confirmed=useRef(0)
  const verified=useRef<ReadContext|undefined>(undefined)
  const [commandSlot,setCommandSlot]=useState<HTMLDivElement|null>(null)
  const [binding,setBinding]=useState({native,grant:host?.grant,epoch:0})
  if(binding.native!==native||binding.grant!==host?.grant){
    setBinding({native,grant:host?.grant,epoch:binding.epoch+1})
    return null
  }
  if(native&&host)return <main aria-label="工作区"><Feedback code="FORBIDDEN"/></main>
  if (revoked || status==='revoked') return <main aria-label="工作区"><section><Notice tone="error">工作区授权已撤销。</Notice></section></main>
  const available=host?enabledPages(host):native?readPages:[]
  return <AssistantSession.Provider value={native}><main data-browser={webReader||undefined} data-agent={view} data-glass={native?"true":undefined} className="workspace-shell" data-navigation={route&&available.length?'enabled':undefined}
    aria-label={route ? pages[route.page] : '无效链接'}>
    {webReader?<PreviewShell browser available={['overview','search','settings']}
      current={['calls','knowledge','impact','honey'].includes(view)?'search':view}
      title={route&&route.page!=='search'?pages[route.page]:undefined} commandRef={setCommandSlot}
      onNavigate={page=>{
        if(page==='search'||page==='settings'||page==='overview')
          navigate(link(route??{page:'overview'},page,native.status()==='connected'?verified.current:undefined))
      }}>
      <span className="web-connection"><bdi>{native.workspace}</bdi><LeaveRemote/></span>
    </PreviewShell>:local?<PreviewShell current={view} counts={v.counts} unread={unread} onNavigate={v.go} onAdd={add}
      title={route&&!['overview','integrations','settings','repositories','pulls'].includes(route.page)?pages[route.page]:undefined}
      commandRef={setCommandSlot} onSearch={v.openSearch}/>:<header>{native&&<WindowControls/>}
      {native?.remote&&<><LeaveRemote/><code>{native.workspace} · {route?.context?.release}</code></>}
      {native?<span className="crumb">工作区　/　{route?.page==='integrations'?'Agent 接入':route?pages[route.page]:'TriAI'}</span>:<div className="brand"><Hexagon aria-hidden="true"/><Droplet aria-hidden="true"/>TriAI</div>}
      <UiButton aria-label="后退" title="后退" onClick={() => history.back()}><ArrowLeft aria-hidden="true"/></UiButton>
      <UiButton aria-label="前进" title="前进" onClick={() => history.forward()}><ArrowRight aria-hidden="true"/></UiButton>
      <div className="command-slot" ref={setCommandSlot}/>
    </header>}
    <ReadingScope key={JSON.stringify([native?.workspace,host?.workspace,host?.generation,native?.generation,binding.epoch])}
      release={route?.context?JSON.stringify([route.context.workspace,route.context.release]):undefined}>
    {!local&&!webReader&&route&&available.length>0&&<WorkspaceNavigation route={route} available={available} verified={verified} native={native}/>}
    <DashboardContext.Provider value={v.dashboard}>
    <CatalogContext.Provider value={v.catalog}>
    <section>
      {local&&status==='connected'&&<div className="dialoguePage" hidden={view!=='chat'}><Chat session={native} key={native.generation}/></div>}
      {local&&extension&&status==='connected'&&<div hidden>
        <Setup picker={extension} extension onActivity={setActivity} addRequest={v.addRequest}/>
      </div>}
      {local&&view==='notifications'?v.inbox:local&&view==='chat'&&status==='connected'?null:route ? <>
        {(!local||!['overview','integrations','settings','repositories','pulls'].includes(route.page))&&<h1>{pages[route.page]}</h1>}
        <Announcement text={'已打开'+pages[route.page]}/>
        <PageBoundary key={JSON.stringify([route.page,route.context?.release])}>

        {native&&!native.remote&&route.page==='pulls'?<Requests session={native} {...nativePullActions(extension,true)}/>:status==='disconnected' ? <Notice tone="error">连接中断。</Notice> :
          <BoundPage {...props} onAdd={add} resolve={resolve} route={route} confirmed={confirmed} commandSlot={commandSlot} verified={verified}
            key={JSON.stringify([route.page,route.context,host?.workspace,host?.generation,native?.workspace,native?.generation,epoch])} />}
        </PageBoundary>
      </> : <>
        <Notice tone="error">链接无效。</Notice>
        <UiButton onClick={() => navigate({page: 'overview'})}>返回概览</UiButton>
      </>}
    </section>
    </CatalogContext.Provider></DashboardContext.Provider>
    {local&&v.menu}
    {native&&!native.remote&&route&&status==='connected'&&route.page!=='tasks'&&(!route.context||route.context.workspace===native.workspace)&&
      <IndexBar activity={activity} key={JSON.stringify([epoch,route.context?.release])} workspace={native.workspace}
        management={native.management} service={native.service} release={route.context?.release}/>}
    </ReadingScope>
  </main></AssistantSession.Provider>
}

const noSubscription=()=>()=>{}
const initialEpoch=()=>0

export function DesktopApp(){return <><ClauseAutomation/><DesktopApproval/><DesktopWindow/></>}
function DesktopWindow() {
  useReadingPreferences()
  const remote=useRemote()
  const [picker,setPicker]=useState(()=>nativeBridge() ? undefined : setupPicker())
  const [session,setSession]=useState<ReturnType<typeof nativeSession>|ErrorCode>()
  const [attempt,retry]=useState(0)
  useEffect(()=>{
    let opened:ReturnType<typeof nativeSession>|undefined
    let retired=false
    let resume=false
    function connect(bridge:NonNullable<ReturnType<typeof nativeBridge>>,promoted:boolean){
      window.removeEventListener('triai:reader-ready',ready)
      setPicker(undefined)
      try {
        opened=nativeSession(bridge)
        if(promoted)navigate({page:'overview'},true)
        setSession(opened)
      } catch (error) {
        opened?.close()
        setSession(error instanceof ServiceError?error.code:'UNAVAILABLE')
      }
    }
    function ready(){
      // The event is only a wake-up. Only the host-installed bridge grants access.
      if(retired||opened)return
      const bridge=nativeBridge()
      if(bridge)connect(bridge,true)
    }
    function leave(){
      retired=true
      window.removeEventListener('triai:reader-ready',ready)
      resume=!!opened&&!opened.grant.aborted
      opened?.close()
    }
    function returning(event:PageTransitionEvent){
      if(event.persisted&&resume)retry(n=>n+1)
    }
    window.addEventListener('pagehide',leave,{once:true})
    window.addEventListener('pageshow',returning)
    const bridge=nativeBridge()
    if(bridge)connect(bridge,false)
    else{
      setSession('UNAVAILABLE')
      window.addEventListener('triai:reader-ready',ready)
    }
    return ()=>{
      retired=true
      window.removeEventListener('triai:reader-ready',ready)
      window.removeEventListener('pagehide',leave)
      window.removeEventListener('pageshow',returning)
      opened?.close()
    }
  },[attempt])
  if(remote)return <Workspace key={remote.generation} native={remote.session}/>
  if (session && typeof session==='object') return <Workspace native={session}/>
  if(picker)return <><StartWorkspace picker={picker}/><QueryApproval/></>
  return <main aria-label="工作区" className="launch-shell"><section className="overview-welcome">
    <DelphiStory/>
    <div className="overview-start">
      <h1>TriAI</h1>
      {
        session ? <Feedback code={session} retry={()=>{setSession(undefined);retry(n=>n+1)}}/> : <Loader title="连接本机服务…"/>}
    </div>
  </section></main>
}
