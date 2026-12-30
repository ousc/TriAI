import {RemoteKeys} from './RemoteKeys'
import {Body} from '../documents/Body'
import {parse} from '../documents/library'
import '../documents/manual.css'
import {useSessionTab} from '../../navigation/useSessionTab'
import skill from '../../../../../integrations/skills/triai/SKILL.md?raw'
import {Button as B} from '@/preview/ui/button'
import PreviewTabs from '@/preview/kokonutui/smooth-tab'
import {Dialog,DialogContent,DialogTitle,DialogTrigger} from '@/preview/ui/dialog'
import {ChevronRight,Terminal,type LucideIcon} from 'lucide-react'
import type {ReactNode} from 'react'
import {CodexMark,ClaudeMark} from '../../ui/clients/marks'
import ParticleButton from '@/components/kokonutui/particle-button'
import AIConnect from '@/components/kokonutui/ai-connect'
import {Button as UiButton} from '../../components/ui/Button'
import { useEffect,useRef,useState,useSyncExternalStore } from 'react'
import { Copy,FileCode2,ShieldCheck,History } from 'lucide-react'
import type { NativeBridge } from '../../api/native'
import type { Release,Service } from '../../api/contracts'
import { Notice } from '../../ui/Controls'
import { activityOf, actions } from '../../api/activity'
import './integrations.css'
import { usePinned } from '../pinned'
import codex from '../../../../../integrations/clients/codex.toml?raw'
import claude from '../../../../../integrations/clients/claude-code.json?raw'



const templates = {
  codex:{label:'Codex',file:'config.toml',config:codex},
  claude:{label:'Claude Code',file:'.mcp.json',config:claude},
}
export type Client = keyof typeof templates
function desktopId(value:unknown):value is string {
  return typeof value==='string'&&value.length===70&&/^local-[0-9a-f]{64}$/.test(value)
}
function configuration(client:Client,workspace?:string,exe="triai"){
  if(!desktopId(workspace))return templates[client].config.replace('"__TRIAI_EXE__"',()=>JSON.stringify(exe))
  const args=['mcp','--desktop',workspace]
  // Every argument is ASCII from a closed alphabet shared by JSON and
  // TOML basic strings. No shell, executable path or environment is embedded.
  if(client==='codex')return '[mcp_servers.triai]\ncommand = '+JSON.stringify(exe)+'\nargs = ['+
    args.map(value=>JSON.stringify(value)).join(', ')+']\n'
  const triai={type:'stdio',command:exe,args}
  return JSON.stringify({mcpServers:{triai}},null,2)+'\n'
}
type Access = {
  configured:boolean; connection:'unknown'|'connected'|'disconnected'|'denied'
  handshake:boolean; source:boolean; skill:'workspace'|'user'|'absent'
}
export type IntegrationHost = {
  read:(context:Release,signal:AbortSignal)=>Promise<Release & {clients:Record<Client,Access>}>
  copy:(template:string)=>Promise<void>
}
export function ClientPanel({client,access,host,workspace}:{
  client:Client;access?:Access;host:Pick<IntegrationHost,'copy'>;workspace?:string
}) {
  const [copyFailed,setCopyFailed]=useState(false)
  const code=useRef<HTMLElement>(null)
  const template=templates[client]
  const [exe,setExe]=useState<string>()
  const native=(window as Window & {__TAURI_INTERNALS__?:{invoke:<T>(name:string)=>Promise<T>}}).__TAURI_INTERNALS__
  useEffect(()=>{
    let active=true
    if(native)native.invoke<string>('triai_cli_path').then(path=>{if(active)setExe(path)}).catch(()=>{if(active)setExe('triai')})
    return ()=>{active=false}
  },[native])
  const config=configuration(client,workspace,exe)
  const prompt='请为 '+template.label+' 配置 TriAI MCP。请将以下配置合并到用户级 '+template.file+'，保留其他服务设置。完成后进行真实 MCP 握手、列出工具并报告结果，如需重启请说明。\n'+config
  const status=!access?'':access.connection==='denied'?'权限不足':access.connection==='disconnected'?'已断开':
    access.connection==='connected' && access.handshake?'在线':'连接未确认'
  function selectTemplate(){
    const selection=window.getSelection()
    if(!selection||!code.current)return
    const range=document.createRange()
    range.selectNodeContents(code.current)
    selection.removeAllRanges()
    selection.addRange(range)
  }
  return <div className="connection-panel" role="group" aria-label={template.label}>
    <div className="connection-heading">
      <h2><FileCode2 aria-hidden size={17}/>MCP · {template.file}</h2>
      <ParticleButton disabled={!!native&&!exe} aria-label="复制模板" pendingLabel="复制中" successLabel="已复制" errorLabel="重试复制"
        icon={<Copy aria-hidden size={16}/>}
        onClick={async()=>{setCopyFailed(false);await host.copy(config)}}
        onError={()=>setCopyFailed(true)}>复制模板</ParticleButton>
    </div>
    {copyFailed&&<div className="connection-heading">
      <span className="connection-copy" role="status">剪贴板不可用</span>
      <UiButton type="button" onClick={selectTemplate}>选中模板</UiButton>
    </div>}
    <pre><code ref={code}>{config}</code></pre>
    <details><summary>接入提示词</summary>
      <p className="my-3 whitespace-pre-wrap break-words">{prompt}</p>
      <ParticleButton disabled={!!native&&!exe} icon={<Copy size={16}/>} pendingLabel="复制中" successLabel="已复制" errorLabel="重试" onClick={()=>host.copy(prompt)}>复制接入提示词</ParticleButton>
    </details>
    <div className="connection-field">
      <span>客户端</span>
      {access?<span>{access.configured?'已配置':'未配置'} · {status}</span>:<Notice>连接未确认</Notice>}
    </div>
    {access&&<>
      <div className="connection-field"><span><ShieldCheck aria-hidden size={16}/>访问权限</span>
        <span>原文{access.source && access.connection!=='denied'?'已授权':'未授权'}</span>
      </div>
      <div className="connection-field"><span>Skill</span>
        <span>{{user:'用户',workspace:'工作区',absent:'未安装'}[access.skill]}</span>
      </div>
    </>}
  </div>
}
function Clients({client,choose}:{client:Client;choose:(id:Client)=>void}){
  return <div className="connection-menu" role="group" aria-label="选择 Agent">
    {(Object.keys(templates) as Client[]).map(id=>{
      const Icon=id==='codex'?CodexMark:ClaudeMark
      return <UiButton type="button" key={id} aria-pressed={client===id} onClick={()=>choose(id)}>
        <span className={'connection-icon '+id}><Icon size={20} aria-hidden/></span>{templates[id].label}
      </UiButton>
    })}
  </div>
}
export function EndpointCheck({bridge,release,inline=false}:{bridge:NativeBridge;release:string;inline?:boolean}){

  const [result,setResult]=useState<boolean|string>()
  const current=useRef(0)
  const active=useRef(true)
  const [disabled,disable]=useState(false)
  useEffect(()=>{
    active.current=true
    disable(false)
    setResult(undefined)
    const off=bridge.subscribe(event=>{
      active.current=event==='connected'
      disable(!active.current)
      current.current++
      setResult(active.current?undefined:event==='revoked'?'FORBIDDEN':'UNAVAILABLE')
    })
    return ()=>{off();active.current=false;current.current++}
  },[bridge,release])
  async function check(){
    if(!bridge.checkMcp||!active.current||result==='pending')return
    const token=++current.current
    setResult('pending')
    try{
      const bundled=await bridge.checkMcp(release)
      if(token===current.current)setResult(typeof bundled==='boolean'?bundled:'BAD_FRAME')
    }catch(error){
      if(token===current.current)setResult(error instanceof Error&&Object.hasOwn(failures,error.message)?error.message:'CHECK_FAILED')
    }
  }
  const failures:Record<string,string>={
    FORBIDDEN:'MCP 权限不足',UNAVAILABLE:'MCP 连接已断开',TIMEOUT:'MCP 检查超时',
    INSTALLATION:'命令行程序校验失败',BAD_FRAME:'MCP 响应不匹配',
    NO_RELEASE:'MCP 无法读取当前发布',BUSY:'MCP 正忙',
  }
  const state=!bridge.checkMcp||result===undefined?'idle':result==='pending'?'waiting':
    typeof result==='boolean'?'linked':'failed'
  if(inline)return <ConnectionRow title="工具发现" desc={
    !bridge.checkMcp?'当前版本不可用':result===undefined?'等待检查':result==='pending'?'检查中…':typeof result==='boolean'?
      result?'8 项只读工具 · Skill 已核验':'8 项只读工具 · Skill 校验失败':failures[result]??'检查失败'
  }>
    <B variant="outline" disabled={disabled||!bridge.checkMcp||state==='waiting'} onClick={()=>void check()}>检查连接</B>
  </ConnectionRow>
  return <AIConnect release={release} state={state} disabled={disabled}
    onCheck={bridge.checkMcp?()=>void check():undefined}>
    {!bridge.checkMcp?'当前安装未提供自检':result==='pending'?'正在核对 MCP 连接…':
      typeof result==='boolean'?<>
        <p>握手成功 · 8 项只读工具 · 发布已核对</p>
        <p style={{color:result?'var(--dim)':'var(--danger)'}}>{result?'随包 Skill 已核验':'随包 Skill 校验失败'}</p>
      </>:result?(Object.hasOwn(failures,result)?failures[result]:'MCP 检查失败'):'尚未检查'}
  </AIConnect>
}
export function ClientTemplates({desktopWorkspace,release,bridge,service,workspaceUI}:{
  workspaceUI?:boolean;
  desktopWorkspace?:string;release?:string;bridge?:NativeBridge;service?:Service
}={}) {
  const [client,choose]=useState<Client>('codex')
  const workspace=desktopId(desktopWorkspace)?desktopWorkspace:undefined
  const panel=(scope?:string)=><ClientPanel key={JSON.stringify([client,scope])} client={client} workspace={scope}
    host={{copy:text=>navigator.clipboard.writeText(text)}}/>
  const feed=service&&activityOf(service)
  if(workspaceUI||service||workspace||bridge)return <ConnectionWorkspace workspace={workspace} release={release} bridge={bridge} feed={feed}/>
  return <div className="connection-layout">
    <Clients client={client} choose={choose}/>
    <section className="connection-card">{panel()}</section>
  </div>
}
export function IntegrationsPage({context,host}:{context:Release;host:IntegrationHost}) {
  const [client,choose]=useState<Client>('codex')
  const {data,reload}=usePinned(context,host.read)
  return <div className="connection-layout">
    <Clients client={client} choose={choose}/>
    <section className="connection-card">
      <div className="connection-heading">
        <span>{context.workspace} · {context.release} · 只读</span>
        <UiButton aria-label={data===false?'重试':'刷新连接'} onClick={reload}>{data===false?'重试':'刷新'}</UiButton>
      </div>
      {data===false?<Notice tone="error">连接检查失败</Notice>:!data?<Notice>连接检查中</Notice>:
        <ClientPanel key={client} client={client} access={data.clients[client]} host={host}/>}
    </section>
  </div>
}

type Feed=NonNullable<ReturnType<typeof activityOf>>
type ConnectionProps={workspace?:string;release?:string;bridge?:NativeBridge;feed?:Feed}
function ConnectionRow({title,desc,children}:{title:string;desc?:ReactNode;children?:ReactNode}){
  return <div className="preferences-row"><span><strong>{title}</strong>{desc&&<small>{desc}</small>}</span>{children}</div>
}
const noEvents:ReturnType<Feed['read']>=[]
const noListen=()=>()=>{}
function ActivityDialog({feed,client,release}:{feed?:Feed;client?:Client;release?:string}){
  const data=useSyncExternalStore(feed?.subscribe??noListen,feed?.read??(()=>noEvents))
  const calls=data.filter(e=>(!client||e.client===client)&&(!release||e.release===release))
  return <Dialog><DialogTrigger asChild>
    <B variant="ghost" size="sm">{client?<>查看<ChevronRight/></>:<><History/>查询记录</>}</B>
  </DialogTrigger><DialogContent aria-describedby={undefined} className="sm:max-w-xl max-h-[80vh] overflow-auto">
    <DialogTitle>查询记录</DialogTitle>
    {calls.length===0&&<small>暂无查询</small>}
    {calls.map(e=><ConnectionRow key={e.key}
      title={(e.client==='codex'||e.client==='claude'?templates[e.client].label:e.client)+' · '+actions[e.op]}
      desc={new Date(e.at).toLocaleString()}>{e.phase==='start'?'查询中':e.phase==='failed'?'失败':e.phase==='cancelled'?'已取消':e.ms+' ms'}</ConnectionRow>)}
  </DialogContent></Dialog>
}
function AgentDetails({client,workspace,release,bridge,feed}:ConnectionProps&{client:Client}){
  const [original,setOriginal]=useState(false)
  const calls=useSyncExternalStore(feed?.subscribe??noListen,feed?.read??(()=>noEvents))
  const last=calls.find(e=>e.client===client&&e.release===release)
  const Mark=client==='codex'?CodexMark:ClaudeMark
  const preview=[
    '使用 MCP 查询，或通过本机 triai query --json 传入下方格式的 JSON。先确认工作区和发布，未指定时向用户确认。不要直接拼接 shell 命令。',
    '', '```json',JSON.stringify({workspace:workspace||'<工作区>',release:release||'<发布>',request:{op:'source_symbols'}},null,2),'```','',
    skill.slice(skill.indexOf('## MCP 查询流程'))
  ].join('\n')
  const querySkill=[
    '---','name: triai','description: 查询 TriAI 版本知识库，核对调用关系与原文证据。','---',
    '# TriAI 查询',preview
  ].join('\n')
  const canCheck=workspace&&release&&bridge?.desktopStore&&bridge.workspace===workspace
  const name=templates[client].label
  return <div className="preferences-content">
    {import.meta.env.MODE==='web'?<RemoteKeys key={client} client={client}/>:<section className="aux-card">
      <h2><Mark size={20}/>{name}<span className="grow"/>
        {last&&<small>{last.phase==='start'?'查询中':last.phase==='failed'?'查询失败':last.phase==='cancelled'?'已取消':'可用'}</small>}
      </h2>
      <ConnectionRow title="MCP 接入" desc={workspace?'stdio · 当前工作区':'stdio · 通用模板'}>
        <Dialog>
          <DialogTrigger asChild><B variant="outline"><Terminal/>查看配置</B></DialogTrigger>
          <DialogContent className="sm:max-w-xl max-h-[84vh] overflow-y-auto" aria-describedby={undefined}>
            <DialogTitle>{name} · 接入配置</DialogTitle>
            {workspace&&<div className="flex gap-2">
              <B variant={original?'ghost':'secondary'} aria-pressed={!original} onClick={()=>setOriginal(false)}>桌面库</B>
              <B variant={original?'secondary':'ghost'} aria-pressed={original} onClick={()=>setOriginal(true)}>通用模板</B>
            </div>}
            <ClientPanel key={JSON.stringify([client,original,workspace])} client={client}
              workspace={original?undefined:workspace} host={{copy:text=>navigator.clipboard.writeText(text)}}/>
          </DialogContent>
        </Dialog>
      </ConnectionRow>
      {canCheck?<EndpointCheck inline bridge={bridge} release={release} key={JSON.stringify([workspace,bridge.generation,release])}/>:
        <ConnectionRow title="工具发现" desc="暂无已发布版本"/>}
      <ConnectionRow title="最近一次 Agent 调用" desc={last?
        new Date(last.at).toLocaleTimeString()+' · '+actions[last.op]+' · '+(last.phase==='start'?'查询中':last.phase==='failed'?'失败':last.phase==='cancelled'?'已取消':last.ms+' ms'):'暂无调用'}>
        {last&&<ActivityDialog feed={feed} release={release} client={client}/>}
      </ConnectionRow>
    </section>}
    <section className="aux-card">
      <h2><FileCode2/>Skill + API</h2>
      <ConnectionRow title="查询技能" desc={client==='codex'?'~/.agents/skills/triai/SKILL.md':'~/.claude/skills/triai/SKILL.md'}>
        <Dialog>
          <DialogTrigger asChild><B variant="outline">查看技能</B></DialogTrigger>
          <DialogContent className="sm:max-w-3xl max-h-[84vh] overflow-hidden grid-rows-[auto_minmax(0,1fr)]" aria-describedby={undefined}>
            <div className="flex flex-wrap items-center justify-between gap-2 pr-8">
            <DialogTitle>{name} · 查询技能</DialogTitle>
            <ParticleButton pendingLabel="复制中" successLabel="已复制" errorLabel="重试复制"
              icon={<Copy aria-hidden size={16}/>} onClick={()=>navigator.clipboard.writeText(querySkill)}>复制技能</ParticleButton>
            </div>
            <div className="min-h-0 overflow-auto pr-3 text-sm leading-7 text-foreground [overflow-wrap:anywhere]">
              <Body body={preview} all={[]} doc={parse({name:'SKILL.md',md:preview,digest:''})} jump={()=>{}}/>
            </div>
          </DialogContent>
        </Dialog>
      </ConnectionRow>
    </section>
  </div>
}
const agentTabs=['codex','claude']
function ConnectionWorkspace(props:ConnectionProps){
  const [client,choose]=useSessionTab<Client>('agent',document.querySelector('main[data-agent="claude"]')?'claude':'codex',agentTabs)
  useEffect(()=>{
    const active=()=>document.querySelector('main[data-agent]')?.getAttribute('data-agent')
    function select(event?:Event){
      const id=event instanceof CustomEvent?event.detail:active()
      if(id==='codex'||id==='claude')choose(id)
    }
    select()
    window.addEventListener('triai:agent-select',select)
    return ()=>window.removeEventListener('triai:agent-select',select)
  },[])
  return <>
    <div className="connection-heading"><h1>Agent 接入</h1><ActivityDialog feed={props.feed} release={props.release}/></div>
    <PreviewTabs label="选择 Agent" className="workspace-tabs max-w-none settings preferences" value={client}
      activeColor="bg-secondary" activeTextColor="text-secondary-foreground"
      onValueChange={value=>{
        if(value!=='codex'&&value!=='claude')return
        choose(value)
        if(document.querySelector('main[data-browser][data-agent]'))
          window.dispatchEvent(new CustomEvent('triai:startup-page',{detail:value}))
      }}
      items={(Object.keys(templates) as Client[]).map(id=>({
        id,title:templates[id].label,
        icon:(id==='codex'?CodexMark:ClaudeMark) as unknown as LucideIcon,
        content:client===id?<AgentDetails {...props} client={id}/>:null
      }))}/>
  </>
}
