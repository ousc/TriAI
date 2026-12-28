import { useEffect,useRef,useState } from 'react'
import { Cable,Copy,FileCode2,Monitor } from 'lucide-react'
import type { NativeBridge } from '../../api/native'
import type { Release } from '../../api/contracts'
import { Notice } from '../../ui/Controls'
import { BrandScene } from '../../ui/brand'
import { usePinned } from '../pinned'
import codex from '../../../../../integrations/clients/codex.toml?raw'
import claude from '../../../../../integrations/clients/claude-code.json?raw'
import cursor from '../../../../../integrations/clients/cursor.json?raw'

// The original templates retain their executable placeholders verbatim.
const templates = {
  codex:{label:'Codex',file:'config.toml',config:codex},
  claude:{label:'Claude Code',file:'.mcp.json',config:claude},
  cursor:{label:'Cursor',file:'.cursor/mcp.json',config:cursor},
}
type Client = keyof typeof templates
function desktopId(value:unknown):value is string {
  return typeof value==='string'&&value.length===70&&/^local-[0-9a-f]{64}$/.test(value)
}
function configuration(client:Client,workspace?:string){
  if(!desktopId(workspace))return templates[client].config
  const args=['mcp','--desktop',workspace]
  // Every argument is ASCII from a closed alphabet shared by JSON and
  // TOML basic strings. No shell, executable path or environment is embedded.
  if(client==='codex')return '[mcp_servers.triai]\ncommand = "triai"\nargs = ['+
    args.map(value=>JSON.stringify(value)).join(', ')+']\n'
  const triai={...(client==='claude'?{type:'stdio'}:{}),command:'triai',args}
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
function ClientPanel({client,access,host,workspace}:{
  client:Client;access?:Access;host:Pick<IntegrationHost,'copy'>;workspace?:string
}) {
  const [message,setMessage]=useState('')
  const template=templates[client]
  const config=configuration(client,workspace)
  const status=!access?'':access.connection==='denied'?'权限不足':access.connection==='disconnected'?'已断开':
    access.connection==='connected' && access.handshake?'在线':'连接未确认'
  async function copy() {
    try { await host.copy(config); setMessage('已复制') }
    catch { setMessage('剪贴板不可用') }
  }
  return <div className="aux-card" role="group" aria-label={template.label}>
    {access ? <><p>{access.configured?'已配置':'未配置'} · {status}</p>
    <p>原文{access.source && access.connection!=='denied'?'已授权':'未授权'}</p>
    <p>Skill · {{user:'用户',workspace:'工作区',absent:'未安装'}[access.skill]}</p></> :
      <Notice>{workspace?template.label+' · ':''}连接未确认</Notice>}
    <h2><BrandScene variant="sync" staticFrame style={{width:60}}/> MCP · {template.file}</h2>
    <pre>{config}</pre>
    {workspace&&<p>若客户端找不到 triai，请将 command 改为随包 CLI 的绝对路径。</p>}
    <button type="button" onClick={()=>void copy()}><Copy aria-hidden="true" size={16}/>复制模板</button>
    <p role="status">{message}</p>
  </div>
}
function EndpointCheck({bridge,release}:{bridge:NativeBridge;release:string}){
  const [result,setResult]=useState<boolean|string>()
  const current=useRef(0)
  const active=useRef(true)
  useEffect(()=>{
    active.current=true
    const off=bridge.subscribe(event=>{
      active.current=event==='connected'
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
      if(token===current.current)setResult(error instanceof Error?error.message:'UNAVAILABLE')
    }
  }
  const failures:Record<string,string>={
    FORBIDDEN:'MCP 权限不足',UNAVAILABLE:'MCP 连接已断开',TIMEOUT:'MCP 检查超时',
    INSTALLATION:'命令行程序校验失败',BAD_FRAME:'MCP 响应不匹配',
    NO_RELEASE:'MCP 无法读取当前发布',BUSY:'MCP 正忙',
  }
  return <section className="aux-card" aria-label="桌面 MCP 自检">
    <div className="aux-line">
      <strong>桌面 MCP · 发布 {release}</strong>
      {bridge.checkMcp&&<button type="button" disabled={result==='pending'} onClick={()=>void check()}>
        <Cable size={16} aria-hidden/>检查连接</button>}
    </div>
    <div role="status" aria-live="polite">
      {!bridge.checkMcp?'当前安装未提供自检':result==='pending'?'正在核对 MCP 连接…':
        typeof result==='boolean'?<>
          <p>握手成功 · 8 项只读工具 · 发布已核对</p>
          <p>{result?'随包 Skill 已核验':'随包 Skill 校验失败'}</p>
        </>:result?(Object.hasOwn(failures,result)?failures[result]:'MCP 检查失败'):'尚未检查'}
    </div>
  </section>
}
export function ClientTemplates({desktopWorkspace,release,bridge}:{
  desktopWorkspace?:string;release?:string;bridge?:NativeBridge
}={}) {
  const [client,choose]=useState<Client>('codex')
  const [original,setOriginal]=useState(false)
  const workspace=desktopId(desktopWorkspace)?desktopWorkspace:undefined
  const selected=original?undefined:workspace
  return <div className="aux">
    {workspace&&<>
      <div className="aux-line" role="group" aria-label="配置模式">
        <button type="button" aria-pressed={!original} onClick={()=>setOriginal(false)}>
          <Monitor aria-hidden="true" size={16}/>桌面库
        </button>
        <button type="button" aria-pressed={original} onClick={()=>setOriginal(true)}>
          <FileCode2 aria-hidden="true" size={16}/>通用模板
        </button>
      </div>
    </>}
    {selected&&release&&bridge?.desktopStore&&bridge.workspace===selected&&
      <EndpointCheck key={JSON.stringify([selected,bridge.generation,release])} release={release} bridge={bridge}/>}
    <div className="aux-line">
      {(Object.keys(templates) as Client[]).map(id=><button key={id} aria-pressed={client===id}
        onClick={()=>choose(id)}>{templates[id].label}</button>)}
    </div>
    <ClientPanel key={JSON.stringify([client,selected])} client={client} workspace={selected}
      host={{copy:text=>navigator.clipboard.writeText(text)}}/>
  </div>
}
export function IntegrationsPage({context,host}:{context:Release;host:IntegrationHost}) {
  const [client,choose]=useState<Client>('codex')
  const {data,reload}=usePinned(context,host.read)
  return <div className="aux">
    <p>{context.workspace} · {context.release} · 只读</p>
    <div className="aux-line">
      {(Object.keys(templates) as Client[]).map(key=><button key={key} aria-pressed={client===key}
        onClick={()=>choose(key)}>{templates[key].label}</button>)}
      <button aria-label={data===false?'重试':'刷新连接'} onClick={reload}>{data===false?'重试':'刷新'}</button>
    </div>
    {data===false?<Notice tone="error">连接检查失败</Notice>:!data?<Notice>连接检查中</Notice>:
      <ClientPanel key={client} client={client} access={data.clients[client]} host={host}/>}
  </div>
}
