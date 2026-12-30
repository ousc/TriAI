import {useContext,useEffect,useRef,useState} from 'react'
import {Copy,Globe,KeyRound,Plus} from 'lucide-react'
import AIConnect from '@/components/kokonutui/ai-connect'
import ParticleButton from '@/components/kokonutui/particle-button'
import {Dialog,DialogContent,DialogTitle} from '@/preview/ui/dialog'
import {Button} from '@/preview/ui/button'
import {Input} from '@/preview/ui/input'
import {Checkbox} from '@/preview/ui/checkbox'
import {api,Account} from '../../web/UserSettings'

type Repo={id:string;name:string;dirs:string[];branches:string[]}
type Key={id:string;name:string;scope:Repo[];rpm:number;parallel:number;calls:number;errors:number;limited:number;last?:number;tool?:string;initialized?:number;discovered?:number;revoked:number;configured:number;pending:number}
type Issued={id:string;code:string}
type Response={origin:string;keys:Key[];repositories:Repo[];issued?:Issued}
const send=(args:object)=>api<Response>('keys',args)
export function McpDomain(){
 const admin=useContext(Account)?.admin
 const [origin,set]=useState('')
 const [notice,say]=useState('')
 async function request(op:string,value?:string|null){
  try{
   const r=await send({op,origin:value})
   set(r.origin);say(op==='settings'?'':'已保存')
  }catch{say('请填写 HTTPS 域名或 localhost 地址')}
 }
 useEffect(()=>{if(admin)void request('settings')},[admin])
 if(!admin)return null
 return <section className="aux-card">
  <h2><Globe/>MCP 接入</h2>
  <div className="preferences-row">
   <span>服务域名<small>用于生成远程接入地址，重置后仅适用于服务器本机</small></span>
   <Input aria-label="服务域名" className="max-w-xs" value={origin} onChange={e=>set(e.target.value)}/>
   <Button variant="outline" onClick={()=>void request('domain',null)}>重置</Button>
   <Button onClick={()=>void request('domain',origin)}>保存</Button>
  </div>
  {notice&&<small role="status">{notice}</small>}
 </section>
}
function status(k:Key){
 return k.revoked?'已吊销':k.pending&&k.configured?'等待轮换':k.discovered?'已发现工具':k.initialized?'已握手':k.configured?'等待握手':'待配置'
}
export function RemoteKeys({client}:{client:'codex'|'claude'}){
 const user=useContext(Account)
 const [data,set]=useState<Response>()
 const [invite,issue]=useState<Issued>()
 useEffect(()=>{if(invite){const t=setTimeout(()=>issue(undefined),600000);return ()=>clearTimeout(t)}},[invite])
 const [modal,show]=useState<'rotate'|'edit'|'prompt'|'revoke'|'delete'>()
 const [id,select]=useState('')
 const [ids,pick]=useState<string[]>([])
 const [filter,search]=useState('')
 const [error,warn]=useState('')
 const [busy,wait]=useState(false)
 const seq=useRef(0)
 const writing=useRef(false)
 const name=client==='codex'?'Codex':'Claude Code'
 const current=data?.keys.find(k=>k.id===id)
 const can=user?.rights.includes('mcp')
 async function request(op:string,params:object={}){
  if(writing.current)return
  const n=++seq.current
  if(op!=='list'){writing.current=true;wait(true)}
  try{
   const result=await send({client,op,...params})
   if(n!==seq.current)return
   set(result);warn('')
   if(op==='list'&&invite&&(result.origin!==data?.origin||result.keys.find(k=>k.id===invite.id)?.pending!==1))issue(undefined)
   if(result.issued){
    issue(result.issued);select(result.issued.id);show('prompt')
   }else if(op!=='list'){show(undefined);issue(undefined)}
  }catch{if(n===seq.current)warn('操作失败，请检查权限和仓库范围后重试')}
  finally{if(op!=='list'){writing.current=false;wait(false)}}
 }
 useEffect(()=>{
  if(!can||busy)return
  void request('list')
  const timer=setInterval(()=>{if(!document.hidden)void request('list')},modal==='prompt'?3000:15000)
  return ()=>{clearInterval(timer)}
 },[can,client,modal,busy,invite])
 function edit(k?:Key){
  select(k?.id??'');pick(k?.scope.map(r=>r.id)??[]);search('');show('edit')
 }
 function prompt(k:Key){
  const code=invite?.id===k.id?invite.code:undefined
  if(!code||!data)return null
  const text=[
   (k.configured?'请替换同名服务的旧凭据，不要重复添加服务。':'')+'请为 '+name+' 自动配置 TriAI 的 Streamable HTTP MCP 服务，名称 triai-'+k.id.slice(0,8)+'。保留其他服务配置。',
   '服务地址 '+data.origin+'/mcp。仅允许查询已授权仓库，禁止修改源码。',
   '一次性接入码 '+code+'（10 分钟内有效）。用 POST '+data.origin+'/mcp/enroll 兑换，接入码放在 Authorization: Bearer 请求头。禁止重定向，不要打印响应或把密钥写入项目。',
   '将响应中的 token 安全保存到当前用户的凭据存储，作为后续 MCP 请求的 Bearer Token。'+(client==='codex'?'使用 bearer_token_env_var 绑定用户环境变量。':'使用用户级 HTTP MCP 配置，以环境变量提供 Authorization。'),
   '完成后执行 initialize、tools/list，再调用 triai_repositories 核对范围。只汇报真实结果，如需重启客户端请告知。'
  ].join('\n')
  return <div className="grid min-w-0 gap-3 py-2">
   <p className="text-sm">复制给 {name}，由它完成接入。接入码仅能兑换一次，10 分钟内有效。{k.configured?'兑换后旧 Key 失效。':''}</p>
   <textarea aria-label="接入提示词" readOnly className="w-full rounded-xl border p-3 text-sm" rows={7} value={text}/>
   <ParticleButton icon={<Copy size={15}/>} pendingLabel="复制中" successLabel="已复制" errorLabel="重试" onClick={()=>navigator.clipboard.writeText(text)}>复制接入提示词</ParticleButton>
  </div>
 }
 if(!can)return <section className="aux-card"><h2>MCP 接入</h2>请联系管理员开通 MCP 接入权限。</section>
 const choices=data?.repositories.filter(r=>r.name.toLowerCase().includes(filter.toLowerCase()))??[]
 return <section className="aux-card">
  <h2><KeyRound/>MCP 接入<span className="grow"/><Button disabled={!data||busy} onClick={()=>edit()}><Plus style={{color:"inherit"}}/>创建 Key</Button></h2>
  {data&&<small>{data.origin}/mcp · {user?.name} 的工作区</small>}
  {error&&<p role="alert">{error}</p>}
  {data&&!data.keys.length&&<div className="preferences-row">尚未配置 {name}</div>}
  {data?.keys.map(k=><div key={k.id} className="grid min-w-0 gap-2 border-b py-4">
   <div className="flex flex-wrap items-center gap-3"><strong>{k.name}</strong><span>{status(k)}</span><span className="grow"/>
    {!k.revoked?<><Button size="sm" variant="outline" disabled={busy} onClick={()=>edit(k)}>修改范围与限速</Button>
     <Button size="sm" variant="outline" disabled={busy} onClick={()=>{if(k.configured){select(k.id);show('rotate')}else void request('issue',{id:k.id})}}>{k.configured?'轮换 Key':'生成接入提示词'}</Button>
     <Button size="sm" variant="ghost" onClick={()=>{select(k.id);show('revoke')}}>吊销</Button></>:null}
    <Button size="sm" variant="ghost" onClick={()=>{select(k.id);show('delete')}}>删除</Button>
   </div>
   <small>只读 · {k.scope.length} 个仓库 · {k.rpm?k.rpm+' 次/分钟':'不限频率'} · {k.parallel?k.parallel+' 并发':'不限并发'}</small>
   <details><summary>授权仓库</summary>{k.scope.map(r=><p key={r.id}>{r.name} · {r.branches.join('、')} {r.dirs.join('、')}</p>)}</details>
   <small>调用 {k.calls} 次 · 失败 {k.errors} 次 · 限流 {k.limited} 次{k.last?' · '+k.tool+' · '+new Date(k.last).toLocaleString():''}</small>
   {!k.revoked&&invite?.id===k.id&&modal!=='prompt'&&prompt(k)}
  </div>)}
  <Dialog open={!!modal} onOpenChange={open=>{if(!open)show(undefined)}}>
   <DialogContent className={modal==='edit'?'mcp-scope-dialog sm:max-w-xl':'max-h-[88dvh] overflow-y-auto sm:max-w-xl'} aria-describedby={undefined}>
    <DialogTitle>{modal==='edit'?current?'修改 Key':'配置接入':modal==='prompt'?name+' · 接入提示词':modal==='rotate'?'轮换 Key':modal==='delete'?'删除 Key':'吊销 Key'}</DialogTitle>
    {modal==='edit'&&<form className="grid gap-4" onSubmit={e=>{
     e.preventDefault()
     const form=new FormData(e.currentTarget)
     void request(current?'edit':'create',{id,name:form.get('name'),ids,rpm:Number(form.get('rpm')),parallel:Number(form.get('parallel'))})
    }}>
     <label>Key 名称<Input name="name" required maxLength={80} defaultValue={current?.name} placeholder={name}/></label>
     <div className="grid grid-cols-2 gap-3">{([['rpm','每分钟调用次数'],['parallel','最大并发数']] as const).map(([key,label])=>
      <label key={key}>{label}<Input type="number" name={key} min="1" placeholder="不限" defaultValue={current?.[key]||''}/></label>)}</div>
     <strong>工作区授权 · 只读 · 已选 {ids.length}</strong>
     <Input value={filter} onChange={e=>search(e.target.value)} placeholder="搜索仓库"/>
     <div className="flex gap-2"><Button type="button" variant="outline" size="sm" onClick={()=>pick([...new Set([...ids,...choices.map(r=>r.id)])])}>全选当前结果</Button><Button type="button" variant="ghost" size="sm" onClick={()=>pick([])}>清空</Button></div>
     <div className="mcp-scope-list">{choices.map(r=><label key={r.id} className="relative flex items-center gap-3 py-2">
      <Checkbox checked={ids.includes(r.id)} onCheckedChange={on=>pick(old=>on?[...old,r.id]:old.filter(x=>x!==r.id))}/>
      <span>{r.name}<small className="block">{r.branches.join('、')} · {r.dirs.join('、')||'全部目录'}</small></span>
     </label>)}</div>
     <Button type="submit" disabled={!ids.length||busy}>{current?'保存修改':'授权并生成接入提示词'}</Button>
    </form>}
    {modal==='prompt'&&current&&<>
      <AIConnect title={name+' · MCP 接入'} release="" disabled={busy} state={current.discovered?'linked':'idle'} onCheck={()=>void request('list')}>{status(current)}</AIConnect>
      {prompt(current)??<small>接入码已使用或过期。需要重新接入时，请生成新的提示词。</small>}
    </>}
    {modal==='rotate'&&current&&<>
     <p>为「{current.name}」生成新的接入提示词。之前未使用的接入码立即作废。新 Key 兑换成功后旧 Key 失效，授权范围、限速和调用统计保留。</p>
     <Button disabled={busy} onClick={()=>void request('rotate',{id})}>确认轮换</Button>
    </>}
    {(modal==='delete'||modal==='revoke')&&current&&<>
     <p>{current.name} 将立即停止访问。{modal==='delete'?'调用统计也将删除。':'调用统计将保留。'}</p>
     <Button variant="destructive" disabled={busy} onClick={()=>void request(modal,{id})}>确认{modal==='delete'?'删除':'吊销'}</Button>
    </>}
    {error&&<p role="alert">{error}</p>}
   </DialogContent>
  </Dialog>
 </section>
}
