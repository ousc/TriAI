import {workspaceBrowser} from '@/api/workspaceBrowser'
import {useState,useEffect,useRef} from 'react'
import {Button} from '@/preview/ui/button'
import {Input} from '@/preview/ui/input'
import {Settings2} from 'lucide-react'
import {api,errorLabel,type Provider} from './client'
import github from '../../ui/clients/github.svg?inline'
import gitcode from '../../components/ui/gitcode.svg?inline'
import './pulls.css'

export function Brand({id}:{id:Provider}){return <span className="pr-brand"><img width="20" height="20" alt="" src={id==='github'?github:gitcode}/>{id==='github'?'GitHub':'GitCode'}</span>}

export type AccountStatus={login?:string;manual:boolean;oauth:boolean;connected:boolean;client?:string}
type Operation='login'|'logout'|'save'|'erase'
type Login={login:string}|{code?:string;url?:string;expires:number;interval:number}
const browser=workspaceBrowser

export function Account({id,initial,expired=false,onUpdate}:{
 id:Provider;initial?:AccountStatus;expired?:boolean;onUpdate?:(status:AccountStatus)=>void
}){
 const key='triai.oauth.client.'+id
 const [status,set]=useState<AccountStatus>(initial??{manual:false,oauth:false,connected:false})
 const [client,configure]=useState(''),[token,change]=useState('')
 const [panel,show]=useState<'token'|'client'|null>(null)
 const [error,fail]=useState(''),[busy,wait]=useState<Operation|'status'|null>('status')
 const [code,display]=useState('')
 const live=useRef(false)
 useEffect(()=>{
  live.current=true
  let active=true
  const read=initial?Promise.resolve(initial):api<AccountStatus>(id,'status')
  read.then(value=>{
   if(!active)return
   set(value)
   let saved=''
   try{if(import.meta.env.MODE!=='web')saved=localStorage.getItem(key)||''}catch{/* optional preference */}
   configure(saved||value.client||'')
  }).catch(e=>{if(active)fail(errorLabel(e))}).finally(()=>{if(active)wait(null)})
  return ()=>{active=false;live.current=false}
 },[id,key,initial])
 async function login(){
  const value=client.trim()
  // Open synchronously in the click handler. Only the public authorization URL
  // reaches this tab; tokens are handled by the local service.
  const tab=browser?window.open('about:blank','_blank'):null
  if(browser&&!tab)throw 'POPUP'
  let navigated=false
  try{
   if(tab)tab.opener=null
   const result=await api<Login>(id,'login',import.meta.env.MODE==='web'?{}:{client:value})
   if(!live.current)return
   if(!('login' in result)){
    if(tab){
     if(!result.url)throw 'FORMAT'
     const target=new URL(result.url)
     const allowed=id==='github'?'https://github.com/login/device':'https://gitcode.com/oauth/authorize'
     if(target.origin+target.pathname!==allowed||target.username||target.password)throw 'FORMAT'
     if(tab.closed)throw 'CANCELLED'
     tab.location.replace(target.href)
     navigated=true
    }
    display(result.code??'')
    const deadline=Date.now()+result.expires*1000
    let next=result.interval
    while(live.current){
     await new Promise(resolve=>window.setTimeout(resolve,Math.max(next,1)*1000))
     if(!live.current)return
     if(Date.now()>=deadline)throw 'EXPIRED'
     const reply=await api<{login:string}|{pending:true;interval:number}>(id,'poll')
     if('login' in reply){tab?.close();break}
     next=reply.interval
    }
   }
   try{if(import.meta.env.MODE!=='web')localStorage.setItem(key,value)}catch{/* session only */}
  }finally{if(tab&&!navigated)tab.close()}
 }
 async function update(op:Operation){
  if(busy)return
  fail('')
  if(op==='login'&&!client.trim()){show('client');return}
  wait(op)
  try{
   if(op==='login')await login()
   else await api(id,op,op==='save'?{token:token.trim()}:{})
   if(!live.current)return
   change('')
   show(null)
   const next=await api<AccountStatus>(id,'status')
   if(live.current){set(next);onUpdate?.(next)}
  }catch(e){fail(errorLabel(e))}
  finally{display('');wait(null)}
 }
 function toggle(target:'token'|'client'){
  change('');fail('');show(panel===target?null:target)
 }
 const {oauth,manual}=status
 const loggedIn=oauth&&(!expired||manual)
 return <div role="group" aria-label={id}>
  <div className="preferences-row">
   <Brand id={id}/>
   <span className="pr-auth-state" role="status">{busy==='login'?'等待浏览器授权':expired?(manual?'Token 已失效':'登录已失效'):manual?(oauth?'Token 优先':'Token 已启用'):oauth?'OAuth 已登录':busy==='status'?'':'未登录'}</span>
   <Button variant="ghost" size="sm" disabled={!!busy} aria-expanded={panel==='token'} onClick={()=>toggle('token')}>{manual?'管理 Token':'配置 Token'}</Button>
   <Button variant={loggedIn?'secondary':'default'} size="sm" disabled={!!busy} onClick={()=>update(loggedIn?'logout':'login')}>{loggedIn?'退出登录':expired&&oauth?'重新登录':'OAuth 登录'}</Button>
   {import.meta.env.MODE!=='web'&&<Button variant="ghost" size="icon-sm" disabled={!!busy} aria-label={id+' OAuth 设置'} aria-expanded={panel==='client'} onClick={()=>toggle('client')}><Settings2/></Button>}
  </div>
  {code&&<div role="status" className="pr-auth-edit">GitHub 设备码 <strong>{code}</strong></div>}
  {panel==='client'&&<div className="pr-auth-edit">
   <Input aria-label={id+' Client ID'} placeholder="OAuth Client ID" autoComplete="off" spellCheck={false} value={client} disabled={!!busy} onChange={e=>configure(e.target.value)}/>
   <Button size="sm" disabled={!!busy||!client.trim()} onClick={()=>update('login')}>前往授权</Button>
   <small>{id==='github'?'GitHub OAuth App · 启用 Device Flow':'GitCode 回调地址 · '+(import.meta.env.MODE==='web'?location.origin+'/__triai/oauth/callback':'http://127.0.0.1:51879/callback')}</small>
  </div>}
  {panel==='token'&&<div className="pr-auth-edit">
   <Input type="password" aria-label={id+' token'} autoComplete="off" spellCheck={false} value={token} disabled={!!busy} placeholder="Access Token" onChange={e=>change(e.target.value)}/>
   <Button size="sm" disabled={!!busy||!token.trim()} onClick={()=>update('save')}>{manual?'更新':'保存'}</Button>
   {manual&&<Button variant="ghost" size="sm" disabled={!!busy} onClick={()=>update('erase')}>移除</Button>}
  </div>}
  {error&&<span role="alert">{error}</span>}
 </div>
}

export function Accounts(){if(!browser&&!('__TAURI_INTERNALS__' in window))return null;return <section className="aux-card"><h2>代码托管</h2><Account id="gitcode"/><Account id="github"/></section>}
