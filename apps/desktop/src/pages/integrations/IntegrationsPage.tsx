import { useState } from 'react'
import { Copy,FileCode2,Monitor } from 'lucide-react'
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
      <Notice>连接未确认</Notice>}
    <h2><BrandScene variant="sync" staticFrame style={{width:60}}/> MCP · {template.file}</h2>
    <pre>{config}</pre>
    <button type="button" onClick={()=>void copy()}><Copy aria-hidden="true" size={16}/>复制模板</button>
    <p role="status">{message}</p>
  </div>
}
export function ClientTemplates({desktopWorkspace}:{desktopWorkspace?:string}={}) {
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
