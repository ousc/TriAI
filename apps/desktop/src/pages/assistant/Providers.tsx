import {AccessChoice} from '../settings/Trust'
import React,{useState} from 'react'
import {ArrowLeft,BrainCircuit,Check,ChevronRight,KeyRound,LoaderCircle,Pencil,Plug,Plus,RefreshCw,Server,Trash2,X} from 'lucide-react'
import * as Collapsible from '@radix-ui/react-collapsible'
import {Button} from '@/preview/ui/button'
import {Input} from '@/preview/ui/input'
import {Switch} from '@/preview/ui/switch'
import {Checkbox} from '@/preview/ui/checkbox'
import {useCatalog,refreshCatalog} from './modelCatalog'
import catalog from './catalog.json'
import {CodexMark,ClaudeMark} from '@/ui/clients/marks'
import {levelName} from './ModelChoice'
import {Select,SelectContent,SelectTrigger,SelectValue,SelectItem} from '@/preview/ui/select'
function Options({label,value,items,change}:{label:string;value:string;items:string[];change:(k:string)=>void}){
 return <Select value={value} onValueChange={change}><SelectTrigger aria-label={label}><SelectValue/></SelectTrigger><SelectContent>{items.map(x=><SelectItem key={x} value={x}>{x}</SelectItem>)}</SelectContent></Select>
}
const connectionLabels={
 checking:'检查中',available:'可用',disconnected:'未连接',login:'需登录',failed:'连接失败',
}
function AgentModels(){
 const {agents,status}=useCatalog()
 return <section aria-label="本地 Agent">
   <div className="tp-line"><h2><Plug aria-hidden/>本地 Agent</h2></div>
   {(['codex','claude'] as const).map(id=>{
     const Mark=id==='claude'?ClaudeMark:CodexMark
     const name=id==='claude'?'Claude Code':'Codex'
     const state=status?.[id]??'disconnected'
     const p=state==='available'?agents.find(agent=>agent.id===id):undefined
     return <Collapsible.Root className="tp-agent" key={id+state}>
       <div className="tp-line">
         <div className="tp-tools">
           <Mark/>
           <div className="tp-info">
             <strong>{name}</strong>
             <span role="status" data-connection={state}>{connectionLabels[state]}</span>
           </div>
         </div>
         <div className="tp-tools">
           {!!p?.models.length&&<Collapsible.Trigger asChild>
             <Button size="sm" variant="ghost" aria-label={name+' 查看模型'}>
               查看模型<ChevronRight aria-hidden/>
             </Button>
           </Collapsible.Trigger>}
           <Button size="sm" variant="outline" aria-label={name+' 重新连接'} disabled={state==='checking'}
             onClick={()=>void refreshCatalog(id)}>
             {state==='checking'?<LoaderCircle aria-hidden className="motion-safe:animate-spin"/>:<RefreshCw aria-hidden/>}
             重新连接
           </Button>
         </div>
       </div>
       {p&&<Collapsible.Content className="tp-agent-models">
         <AccessChoice agent={id}/>
         {p.models.map(model=><div className="tp-entry" key={model}>
           <div className="tp-model-name" title={p.ids[model]}>
             {model}{p.current===model&&<small>默认</small>}
           </div>
           {!!p.reasoning[model]?.length&&<div className="tp-efforts" aria-label="推理级别">
             {p.reasoning[model].map(x=><span key={x} data-current={p.defaults[model]===x}
               title={p.levels[model]?.[x]}>{levelName(x)}</span>)}
           </div>}
         </div>)}
       </Collapsible.Content>}
     </Collapsible.Root>
   })}
 </section>
}
const formats=['openai-completions','openai-responses','anthropic-messages','google-generative-ai']
const apiCatalog:Record<string,{api:string;id:string;baseUrl:string}[]>=catalog
function preset(key:string){
 const rows=apiCatalog[key]
 return {...edit(),name:key,baseUrl:rows[0].baseUrl,preset:key,format:rows[0].api,models:rows.filter(row=>row.api===rows[0].api&&row.baseUrl===rows[0].baseUrl).map(row=>model(row.id))}
}
import './providers.css'

export type Provider={
  needsKey?:boolean;preset?:string;format?:string;id:string;name:string;baseUrl:string;models:string[];enabled:boolean;key:string
  reasoning:Record<string,string[]>
}
type Props={providers:Provider[];setProviders:React.Dispatch<React.SetStateAction<Provider[]>>}
type Model={id:string;name:string;levels:string[]}
type Draft=Omit<Provider,'models'|'reasoning'>&{models:Model[]}
const levels:Record<string,string>={low:'低',medium:'中',high:'高'}
const model=(name='',values:string[]=[]):Model=>({id:crypto.randomUUID(),name,levels:[...values]})
function edit(item?:Provider):Draft{
  return {
    preset:item?.preset,format:item?.format??formats[0],id:item?.id??crypto.randomUUID(),name:item?.name??'',baseUrl:item?.baseUrl??'',
    enabled:item?.enabled??true,key:item?.key??'',
    models:item?.models.length?item.models.map(name=>model(name,Object.hasOwn(item.reasoning??{},name)?item.reasoning[name]:[])):[model()]
  }
}
function validEndpoint(value:string){
  try{
    const url=new URL(value)
    if(url.protocol!=='https:'&&!['localhost','127.0.0.1','[::1]'].includes(url.hostname))return false
    return /^https?:\/\//i.test(value)&&!/[\s?#\\]/.test(value)&&!url.username&&!url.password&&!!url.hostname
  }catch{return false}
}

export function Providers({providers,setProviders}:Props){
  const [replaceKey,replace]=useState(false)
  const [draft,change]=useState<Draft>()
  const [removing,remove]=useState<string>()
  const [error,warn]=useState('')
  const existing=providers.some(p=>p.id===draft?.id)
  function open(p?:Provider){remove(undefined);warn('');replace(false);change(p?edit(p):preset('deepseek'))}
  function patch(partial:Partial<Draft>){
    warn('')
    change(current=>current&&({...current,...partial}))
  }
  function updateModel(id:string,partial:Partial<Model>){
    if(draft)patch({models:draft.models.map(m=>m.id===id?{...m,...partial}:m)})
  }
  function save(){
    if(!draft)return
    const name=draft.name.trim(),baseUrl=draft.baseUrl.trim()
    if(!name)return warn('请输入提供商名称')
    if(providers.some(p=>p.id!==draft.id&&p.name.toLowerCase()===name.toLowerCase()))return warn('提供商名称重复')
    if(!validEndpoint(baseUrl))return warn('请使用 HTTPS 或本机回环地址')
    const saved=providers.find(p=>p.id===draft.id)
    if(saved?.key&&saved.baseUrl!==baseUrl&&!replaceKey&&draft.key)return warn('地址已修改，请重新输入密钥')
    if(draft.key&& !/^[ -~]+$/.test(draft.key))return warn('密钥格式错误')
    const models=draft.models.map(m=>m.name.trim())
    if(!models.length||models.some(m=>!m))return warn('请填写模型名称')
    if(new Set(models).size!==models.length)return warn('模型名称重复')
    const item:Provider={needsKey:!!draft.key,preset:draft.preset,format:draft.format,id:draft.id,name,baseUrl,models,enabled:draft.enabled,key:draft.key.trim(),
      reasoning:Object.fromEntries(draft.models.filter(m=>m.levels.length).map(m=>[m.name.trim(),[...m.levels]]))}
    setProviders(prev=>existing?prev.map(p=>p.id===item.id?item:p):[...prev,item])
    change(undefined);warn('')
  }
  return <section className="tri-providers">
    {!draft&&<><AgentModels/>
      <div className="tp-line tp-custom"><h2><Server aria-hidden/>自定义提供商</h2>
      <Button size="sm" variant="secondary" onClick={()=>open()}><Plus/>添加模型提供商</Button></div>
      </>}
    {!draft&&providers.map(p=><div key={p.id} className="tp-service">
      <div className="tp-line">
        <div className="tp-info">
          <strong>{p.name}{p.needsKey&&!p.key?" · 重新输入密钥":""}</strong>
          <span title={p.baseUrl}>{p.baseUrl}</span>
        </div>
        {removing===p.id?<div className="tp-tools">
          <Button size="sm" variant="ghost" onClick={()=>remove(undefined)}>取消</Button>
          <Button size="sm" variant="destructive" onClick={()=>{
            setProviders(prev=>prev.filter(item=>item.id!==p.id));remove(undefined)
          }}>确认删除</Button>
        </div>:<div className="tp-tools">
          <Switch checked={p.enabled} aria-label={'启用 '+p.name} onCheckedChange={enabled=>
            setProviders(prev=>prev.map(item=>item.id===p.id?{...item,enabled}:item))}/>
          <Button size="icon-sm" variant="ghost" aria-label={'编辑 '+p.name} onClick={()=>open(p)}><Pencil/></Button>
          <Button size="icon-sm" variant="ghost" aria-label={'删除 '+p.name} onClick={()=>remove(p.id)}><Trash2/></Button>
        </div>}
      </div>
      <details className="tp-list"><summary><ChevronRight size={14}/>{p.models.length} 个模型 · {p.format}</summary><div className="tp-models">{p.models.map(name=><span key={name}>
        {Object.hasOwn(p.reasoning??{},name)&&!!p.reasoning[name]?.length&&<BrainCircuit aria-label="支持推理"/>}{name}
      </span>)}</div></details>
    </div>)}
    {draft&&<div className="tp-edit">
      <div className="tp-line">
        <div className="tp-tools"><Button size="icon-sm" variant="ghost" aria-label="返回模型提供商" title="返回" onClick={()=>{change(undefined);warn('')}}><ArrowLeft/></Button><strong>{existing?'编辑模型提供商':'添加模型提供商'}</strong></div>
        <label className="tp-tools">启用<Switch checked={draft.enabled} onCheckedChange={enabled=>patch({enabled})}/></label>
      </div>
      {!existing&&<div className="tp-tools">{['第三方模型提供商','自定义模型 API'].map((x,i)=><Button size="sm" key={x} aria-pressed={!!draft.preset===!i} variant={!!draft.preset===!i?'secondary':'ghost'} onClick={()=>{if(!!draft.preset===!i)return;warn('');change(i?edit():preset('deepseek'))}}>{x}</Button>)}</div>}
      {draft.preset&&<div className="tp-field">提供商<Options label="第三方提供商" items={Object.keys(apiCatalog).filter(k=>formats.includes(apiCatalog[k][0].api))} value={draft.preset} change={k=>{if(k!==draft.preset)change(preset(k))}}/></div>}
      <label className="tp-field">名称
        <Input autoFocus value={draft.name} placeholder="提供商名称" onChange={e=>patch({name:e.currentTarget.value})}/>
      </label>
      <div className="tp-field">接口协议{draft.preset?<code>{draft.format}</code>:<Options label="接口协议" items={formats} value={draft.format??formats[0]} change={format=>patch({format})}/>}</div>
      <label className="tp-field">API 地址
        <Input readOnly={!!draft.preset} value={draft.baseUrl} spellCheck={false} autoComplete="off" placeholder="https://api.example.com/v1"
          onChange={e=>patch({baseUrl:e.currentTarget.value})}/>
      </label>
      <div className="tp-field"><span><KeyRound/> API 密钥</span>
        <div className="tp-tools">
          {existing&&!replaceKey&&draft.key?<><code>••••••••</code><Button size="sm" variant="ghost" onClick={()=>{replace(true);patch({key:''})}}>更换密钥</Button></>:<Input type="password" aria-label="API 密钥" autoComplete="new-password" spellCheck={false}
            placeholder="仅本次启动有效" value={draft.key} onChange={e=>patch({key:e.currentTarget.value})}/>}
          <Button variant="ghost" size="icon-sm" aria-label="清空密钥" title="清空密钥" disabled={!draft.key}
            onClick={()=>patch({key:''})}><X/></Button>
        </div>
      </div>
      <div className="tp-line">
        <strong>模型</strong>
        <Button size="sm" variant="ghost" onClick={()=>patch({models:[...draft.models,model()]})}><Plus/>添加模型</Button>
      </div>
      <div className="tp-edit-models">{draft.models.map((m,index)=><div key={m.id} className="tp-model">
        <div className="tp-tools">
          <Input aria-label={'模型名称 '+(index+1)} value={m.name} spellCheck={false} autoComplete="off"
            placeholder="模型 ID" onChange={e=>updateModel(m.id,{name:e.currentTarget.value})}/>
          <Button size="icon-sm" variant="ghost" aria-label={'删除模型 '+(index+1)}
            onClick={()=>patch({models:draft.models.filter(x=>x.id!==m.id)})}><Trash2/></Button>
        </div>
        <div className="tp-levels">
          <label><Switch size="sm" checked={m.levels.length>0}
            aria-label={'启用推理 '+(m.name||index+1)}
            onCheckedChange={checked=>updateModel(m.id,{levels:checked?Object.keys(levels):[]})}/>推理</label>
          {!!m.levels.length&&[...new Set([...Object.keys(levels),...m.levels])].map(level=>
            <label key={level}><Checkbox checked={m.levels.includes(level)} onCheckedChange={checked=>
              updateModel(m.id,{levels:checked?[...m.levels,level]:m.levels.filter(v=>v!==level)})}/>
              {Object.hasOwn(levels,level)?levels[level]:level}</label>)}
        </div>
      </div>)}
      </div>{error&&<span className="tp-error" role="alert">{error}</span>}
      <div className="tp-tools tp-save">
        <Button variant="ghost" onClick={()=>{change(undefined);warn('')}}>取消</Button>
        <Button onClick={save}><Check/>保存</Button>
      </div>
    </div>}
  </section>
}
