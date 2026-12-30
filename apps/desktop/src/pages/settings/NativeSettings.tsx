import {OAuthSettings} from "../../web/OAuthSettings"
import {McpDomain} from '../integrations/RemoteKeys'
import {Account,CurrentAccount,UserSettings} from '../../web/UserSettings'
import {DocumentRelations} from './DocumentRelations'
import {ClausePreference} from '../assistant/ClauseAutomation'
import {Transfer} from './Transfer'
import {ArrowLeftRight,Users} from 'lucide-react'
import {useSessionTab} from '../../navigation/useSessionTab'
import {Storage} from './Storage'
import {useCatalog} from '../assistant/modelCatalog'
import {AccessChoice} from './Trust'
import {Switch} from '@/preview/ui/switch'
import {failureAlerts,setFailureAlerts} from '../tasks/Inbox'
import {Model} from './Model'
import {Accounts} from '../pulls/Accounts'
import {type ReactNode, useContext, useLayoutEffect, useRef, useState, useSyncExternalStore} from 'react'
import {Bell, Play, Boxes, CalendarClock, ChevronRight, Database, FolderGit2, HardDrive, KeyRound, Server, ShieldCheck, Trash2} from 'lucide-react'
import {Button} from '@/preview/ui/button'
import {Select} from '../../components/ui/Select'
import SmoothTab from '@/preview/kokonutui/smooth-tab'
import AISchedule from '../../components/kokonutui/ai-schedule'
import type {Context} from '../../api/contracts'
import type {nativeSession} from '../../api/native'
import type {Management} from '../../api/repositoryManagement'
import {activityOf} from '../../api/activity'
import {navigate} from '../../navigation/routes'
import {Notice} from '../../ui/Controls'
import {checkStatus, type Policy, type SyncStatus} from '../repositories/sync'
import {ActivityPreference,LocalSettings,Revoke} from './SettingsPage'
import './preferences.css'

const baseGroups = [
  ['服务与权限',Server],
  ['索引与存储',HardDrive],
  ['通知与外观',Bell],
  ['模型提供商',Boxes],
  ['导入和导出',ArrowLeftRight],
] as const

const adminGroups=[...baseGroups,['用户管理',Users]] as const
const sections=['service','index','notifications','models','transfer','users']
const settingTabs=sections.map((_,i)=>String(i))
const selector='triai:settings-select'
function Preferences({service,index}:{service:ReactNode;index:ReactNode}){
  const account=useContext(Account)
  const member=import.meta.env.MODE==='web'&&!account?.admin
  const groups=import.meta.env.MODE==='web'&&account?.admin?adminGroups:baseGroups
  const [section,setSection]=useSessionTab<string>('settings',member?'2':'0',member?['2']:settingTabs.slice(0,groups.length))
  const [alerts,setAlerts]=useState(failureAlerts)
  useLayoutEffect(()=>{
    function select(event?:Event){
      let target=event instanceof CustomEvent?event.detail:undefined
      try{
        target=target??sessionStorage.getItem(selector)
        sessionStorage.removeItem(selector)
      }catch{ /* An in-window event still works if storage is unavailable. */ }
      const tab=sections.indexOf(target)
      if(tab>=0&&tab<groups.length&&(!member||tab===2))setSection(String(tab))
    }
    select()
    window.addEventListener(selector,select)
    return ()=>window.removeEventListener(selector,select)
  },[groups,member,setSection])
  const appearance=<>
    {member&&<CurrentAccount/>}
    <section className="aux-card">
      <h2><Bell aria-hidden/>通知与外观</h2>
      <label>同步失败时提醒<Switch checked={alerts} onCheckedChange={enabled=>{
        setFailureAlerts(enabled)
        setAlerts(failureAlerts())
      }}/></label>
      <LocalSettings appearance/>
      <div className="preferences-row"><span>开场动画<small>仅首次启动播放</small></span>
        <Button variant="outline" onClick={()=>window.dispatchEvent(new Event('triai:replay-intro'))}><Play/>重播</Button>
      </div>
    </section>
  </>
  const panels=[
    <>{service}{import.meta.env.MODE==='web'&&<><CurrentAccount/><OAuthSettings/><McpDomain/></>}<Accounts/></>,
    <><Storage/><ClausePreference/>{index}</>,
    appearance,<Model/>,<Transfer/>,<UserSettings/>,
  ]
  return <><h1>设置</h1><SmoothTab className="workspace-tabs max-w-none settings preferences" label="设置分类" value={section}
    activeColor="bg-secondary" activeTextColor="text-secondary-foreground"
    onValueChange={setSection}
    items={groups.map(([title,icon],i)=>({
      title,icon,id:String(i),
      content:section===String(i)?<div className="preferences-content">
        {panels[i]}
      </div>:undefined,
    })).filter(item=>!member||item.id==="2")}/></>
}

function ServiceOptions(){
  const key='triai:keep-service'
  const [enabled,setEnabled]=useState(()=>{
    try{return localStorage.getItem(key)==='on'}catch{return false}
  })
  const [failed,fail]=useState(false)
  return <>
    <label>关闭时最小化<Switch checked={enabled} onCheckedChange={next=>{
      try{
        localStorage.setItem(key,next?'on':'off')
        setEnabled(next)
        fail(false)
      }catch{fail(true)}
    }}/></label>
    {failed&&<Notice tone="error">保存失败</Notice>}
    <AccessChoice/>
  </>
}

function Access({openAgents,store}:{openAgents:()=>void;store?:ReturnType<typeof activityOf>}){
  const {agents,loading}=useCatalog()
  return <section className="aux-card">
    <h2><KeyRound aria-hidden/>访问管理</h2>
    <div className="preferences-row"><span>Agent 接入<small>{loading?'正在读取':agents.length+' 个本地客户端'}</small></span><Button variant="ghost" onClick={openAgents}>管理<ChevronRight aria-hidden/></Button></div>
    <ActivityPreference/>
    {store&&<ActivityHistory store={store}/>}
  </section>
}

export function StartupSettings({openAgents,openRepos,browser}:{browser?:boolean;openAgents:()=>void;openRepos:()=>void}){
  return <Preferences service={browser?null:<><section className="aux-card">
    <h2><Server aria-hidden/>本地服务</h2>
    <div className="preferences-row"><span>知识库服务<small>本机 · stdio</small></span><Button variant="ghost" onClick={openRepos}>选择仓库<ChevronRight aria-hidden/></Button></div>
  <ServiceOptions/>
  </section><Access openAgents={openAgents}/></>} index={<section className="aux-card">
    <h2><Database aria-hidden/>工作区索引</h2>
    <div className="preferences-row"><span>仓库与分支</span><Button variant="ghost" onClick={openRepos}>管理<ChevronRight aria-hidden/></Button></div>
  </section>}/>
}

function ActivityHistory({store}:{store:NonNullable<ReturnType<typeof activityOf>>}){
  const rows=useSyncExternalStore(store.subscribe,store.read)
  return <div className="preferences-row"><span>本次查询记录<small>{rows.length} 条 · 仅当前会话</small></span>
      <Button variant="outline" disabled={!rows.length} onClick={()=>store.clear()}><Trash2 aria-hidden/>清空</Button>
    </div>
}

// Only mount a scheduler after opening the indexing section. The repository
// must belong to this window's live management grant, even on a revision retry.
function Schedule({management,repository}:{management:Management;repository:string}){
  const [status,update]=useState<SyncStatus>()
  const [failed,fail]=useState(false)
  const [pending,setPending]=useState(false)
  const current=useRef<AbortController|null>(null)
  const {workspace,grant}=management
  async function request(policy?:Policy){
    if(current.current||grant.aborted||!management.repositories.includes(repository))return
    const ctrl=new AbortController()
    current.current=ctrl
    setPending(true)
    fail(false)
    const scope={workspace,repository}
    try{
      const result=await management.request(policy&&status
        ? {...scope,action:'configure',revision:status.revision,...policy}
        : {...scope,action:'status'},ctrl.signal)
      if(ctrl.signal.aborted||grant.aborted)return
      update(checkStatus(scope,result,status))
      if(policy)window.dispatchEvent(new Event('triai:index-activity'))
    }catch{
      if(!ctrl.signal.aborted&&!grant.aborted)fail(true)
    }finally{
      if(current.current===ctrl){current.current=null;setPending(false)}
    }
  }
  useLayoutEffect(()=>{
    void request()
    return ()=>{current.current?.abort();current.current=null}
  },[management,repository])
  if(failed)return <div className="preferences-row"><Notice tone="error">同步计划未确认</Notice>
    <Button onClick={()=>void request()}>重新读取</Button></div>
  if(!status)return <Notice>读取同步计划中</Notice>
  return <fieldset disabled={pending} aria-busy={pending}>
    <AISchedule key={status.revision} enabled={status.enabled} paused={status.paused} seconds={status.interval_seconds}
      lastSuccess={status.last_success} nextSync={status.next_sync} onConfigure={policy=>void request(policy)}/>
  </fieldset>
}

function Schedules({management}:{management:Management}){
  const [picked,pick]=useState('')
  const repository=management.repositories.includes(picked)?picked:management.repositories[0]
  if(!repository)return null
  return <section className="aux-card">
    <h2><CalendarClock aria-hidden/>定时同步</h2>
    <div className="preferences-row">仓库<Select aria-label="同步仓库" value={repository} onValueChange={pick}>
      {management.repositories.map(id=><Select.Option key={id} value={id}>{id}</Select.Option>)}
    </Select></div>
    <Schedule key={repository} management={management} repository={repository}/>
  </section>
}

export function NativeSettings({session,context}:{
  session:ReturnType<typeof nativeSession>;context?:Context
}){
  const {workspace,generation,management,settings}=session
  const active=useSyncExternalStore(listener=>{
    management?.grant.addEventListener('abort',listener)
    return ()=>management?.grant.removeEventListener('abort',listener)
  },()=>!!management&&!management.grant.aborted&&management.workspace===workspace)
  if(session.status()!=='connected'||context&&context.workspace!==workspace)
    return <Notice tone="error">工作区授权不可用</Notice>
  if(session.remote)return <Model/>
  const sources=new Set(settings.sources)
  if(active&&management?.source)sources.add('调用原文')
  if(active&&management?.search)sources.add('检索片段')
  const store=activityOf(session.service)
  const scope=context&&{workspace,release:context.release}
  const service=<>
    <section className="aux-card">
      <h2><Server aria-hidden/>本地服务</h2>
      <dl>
        <dt><span>知识库服务<small>本机 · stdio</small></span></dt><dd className="settings-connected">已连接</dd>
        <dt>工作区</dt><dd><bdi>{workspace}</bdi></dd>
      </dl>
      <ServiceOptions/>
    </section>
    <Access openAgents={()=>navigate({page:'integrations',context:scope})} store={store}/>
    <section className="aux-card">
      <h2><ShieldCheck aria-hidden/>工作区授权</h2>
      <dl>
        <dt>当前窗口</dt><dd>允许查询</dd>
        <dt>仓库管理</dt><dd>{active?management?.repositories.length+' 个仓库':'未授权'}</dd>
        <dt>原文范围</dt><dd>{sources.size?[...sources].join('、'):'未授权'}</dd>
      </dl>
      {settings.revoke&&<Revoke key={JSON.stringify([workspace,generation,context?.release])}
        run={settings.revoke} workspace={workspace} windowOnly/>}
    </section>
  </>
  const index=<>
    {scope&&<DocumentRelations key={generation} service={session.service} context={scope}/>}
    <section className="aux-card">
      <h2><Database aria-hidden/>工作区索引</h2>
      <dl>
        <dt>当前版本</dt><dd><bdi>{context?.release??'尚未发布'}</bdi></dd>
        {context&&<>
          <dt>知识快照</dt><dd>{context.snapshots.length}</dd>
          <dt>构建目标</dt><dd>{context.targets.length}</dd>
          <dt>规则版本</dt><dd>{context.rule_version}</dd>
        </>}
      </dl>
      {active&&<div className="preferences-row"><span>仓库与分支</span><Button variant="ghost" onClick={()=>navigate({page:'repositories',context:scope})}><FolderGit2 aria-hidden/>管理</Button></div>}
    </section>
    {active&&management&&<Schedules management={management}/>}
  </>
  return <Preferences service={service} index={index}/>
}
