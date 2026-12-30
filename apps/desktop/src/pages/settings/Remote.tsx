import {useEffect,useRef,useState,useSyncExternalStore} from 'react'
import {Server} from 'lucide-react'
import {nativeSession,type NativeEvent} from '../../api/native'
import {protocol} from '../../api/generated'
import {navigate} from '../../navigation/routes'
import {Button} from '@/preview/ui/button'
import {Input} from '@/preview/ui/input'
import {invoke,errorLabel,type Session} from '../pulls/client'

type Receipt={generation:string;workspace:string;release:string}
type Remote=Receipt&{session:Session;endpoint:string;stop:()=>void}
const listeners=new Set<()=>void>()
let current:Remote|undefined
let attempt:string|undefined
const snapshot=()=>current
async function command<T>(op:string,params:object):Promise<T>{
 if(import.meta.env.MODE==='web'||(import.meta.env.DEV&&import.meta.env.MODE==='browser')){
  const web=await import('../../web/http')
  return web.command<T>(op,params)
 }
 return invoke<T>('triai_remote',{op,params})
}
function retire(generation:string){
 void command('disconnect',{generation}).catch(()=>{})
}
function abort(id?:string){
 if(!id||attempt!==id)return
 attempt=undefined
 void command('abort',{attempt:id}).catch(()=>{})
}
function disconnect(){
 abort(attempt)
 const previous=current
 if(!previous)return
 current=undefined
 previous.stop()
 previous.session.close()
 retire(previous.generation)
 navigate({page:'overview'},true)
 listeners.forEach(fn=>fn())
}
function subscribe(listener:()=>void){
 listeners.add(listener)
 window.addEventListener('pagehide',disconnect)
 return ()=>{
  listeners.delete(listener)
  if(!listeners.size){
   window.removeEventListener('pagehide',disconnect)
   // StrictMode immediately resubscribes on its development-only remount.
   queueMicrotask(()=>{if(!listeners.size)disconnect()})
  }
 }
}
export function useRemote(){return useSyncExternalStore(subscribe,snapshot)}
function attach(receipt:Receipt,endpoint:string):Remote{
 const {generation,workspace,release}=receipt
 let notify:((event:NativeEvent)=>void)|undefined
 let stopped=false
 let polling=false
 const stop=()=>{stopped=true;window.clearInterval(timer)}
 const interrupted=()=>{
  if(stopped||current?.generation!==generation)return
  stop()
  notify?.('disconnected')
  retire(generation)
  // Keep the disconnected view isolated until the user explicitly returns.
 }
 const session=nativeSession({remote:true,protocol,workspace,generation,
  async send(frame){
   if(stopped||current?.generation!==generation)throw Error('CLOSED')
   if(frame.args.workspace!==workspace||frame.args.release!==undefined&&frame.args.release!==release)
    return {id:frame.id,error:'FORBIDDEN'}
   try{
    return await command('send',{generation,frame})
   }catch(error){
    const code=String(error)
    if(['BUSY','TIMEOUT','CANCELLED','FORBIDDEN','BAD_FRAME','DUPLICATE_REQUEST'].includes(code))return {id:frame.id,error:code}
    interrupted()
    throw error
   }
  },
  async cancel(id){if(!stopped)await command('cancel',{generation,id})},
  subscribe(fn){notify=fn;return()=>{notify=undefined}},
 })
 const timer=window.setInterval(()=>{
  if(stopped||polling||current?.generation!==generation)return
  polling=true
  void command('status',{generation}).catch(interrupted).finally(()=>{polling=false})
 },10_000)
 session.grant.addEventListener('abort',()=>{stop();retire(generation)},{once:true})
 return {...receipt,session,endpoint,stop}
}
export function RemoteSettings(){
 const deployed=import.meta.env.MODE==='web'
 const [address,setAddress]=useState(()=>deployed?new URL('/mcp',location.href).href:'')
 const [workspace,setWorkspace]=useState(()=>deployed?import.meta.env.VITE_TRIAI_WORKSPACE??'':'')
 const credential=useRef<HTMLInputElement>(null)
 const [busy,setBusy]=useState(false),[error,fail]=useState('')
 const owned=useRef<string|undefined>(undefined)
 const peer=useRemote()
 useEffect(()=>()=>{abort(owned.current);owned.current=undefined},[])
 const cancel=()=>{
  abort(owned.current)
  owned.current=undefined
  setBusy(false)
 }
 async function connect(){
  if(owned.current||current||attempt)return
  const endpoint=address.trim()
  const token=credential.current?.value.trim()??''
  let url:URL
  try{url=new URL(endpoint)}catch{return fail('请输入 HTTP 或 HTTPS 服务地址')}
  if(!/^https?:\/\//i.test(endpoint)||/[?#\\\s]/.test(endpoint)||url.username||url.password)
   return fail('请检查服务地址')
  if(!/^[a-zA-Z0-9._-]{1,128}$/.test(workspace.trim()))return fail('请检查工作区 ID')
  if(token&&!/^[a-zA-Z0-9._~+/=-]{1,4096}$/.test(token))return fail('请检查访问令牌')
  if(token&&url.protocol==='http:'&&!['localhost','[::1]'].includes(url.hostname)&&!/^127\.\d+\.\d+\.\d+$/.test(url.hostname))
   return fail('远程令牌需使用 HTTPS')
  const id=crypto.getRandomValues(new Uint32Array(4)).join('-')
  attempt=owned.current=id
  setBusy(true);fail('')
  let receipt:Receipt|undefined
  try{
    receipt=await command<Receipt>('connect',{endpoint,token,workspace:workspace.trim(),attempt:id})
    if(attempt!==id||owned.current!==id){retire(receipt.generation);return}
    if(receipt.workspace!==workspace.trim()||!receipt.release?.trim()||!receipt.generation)throw Error('BAD_PROTOCOL')
    const next=attach(receipt,endpoint)
    if(credential.current)credential.current.value=''
    attempt=owned.current=undefined
    current=next
    setBusy(false)
    // Publish the new session before navigating so local effects cannot
    // consume a remote workspace/release pair in a synchronous route update.
    listeners.forEach(fn=>fn())
    navigate({page:'search',context:{workspace:next.workspace,release:next.release}},true)
  }catch(e){
    if(receipt)retire(receipt.generation)
    if(owned.current!==id)return
    const messages:Record<string,string>={
     TIMEOUT:'连接超时',HTTP:'无法连接远程后端',BAD_PROTOCOL:'远端 MCP 不兼容',
     AUTH:'请检查访问令牌',FORBIDDEN:'工作区未授权',NOT_FOUND:'未找到服务端点',
     UNAVAILABLE:'远端服务不可用',INSECURE:'远程令牌需使用 HTTPS',
    }
    fail(messages[e instanceof Error?e.message:String(e)]||errorLabel(e))
  }finally{
   if(attempt===id)attempt=undefined
   if(owned.current===id){owned.current=undefined;setBusy(false)}
  }
 }
 return <section className="aux-card"><h2><Server/>{deployed?'连接知识库':'远程后端'}</h2>
 {peer?<div className="preferences-row"><span>{peer.endpoint} · {peer.workspace} · {peer.release}</span><Button variant="outline" onClick={disconnect}>{import.meta.env.MODE==='web'?'断开连接':'返回本地'}</Button></div>:
 <form className="pr-settings" autoComplete="off" onSubmit={e=>{e.preventDefault();void connect()}} onChange={()=>fail('')}>
  <Input disabled={busy} readOnly={deployed} required type="url" spellCheck={false} autoCapitalize="none" placeholder="https://host/mcp" aria-label="服务地址" value={address} onChange={e=>setAddress(e.target.value)}/>
  <Input disabled={busy} required spellCheck={false} autoCapitalize="none" placeholder="工作区 ID" aria-label="工作区 ID" value={workspace} onChange={e=>setWorkspace(e.target.value)}/>
  <Input disabled={busy} ref={credential} type="password" autoComplete="off" placeholder="访问令牌（可选）" aria-label="远程访问令牌"/>
  {busy?<Button type="button" variant="outline" onClick={cancel}>取消连接</Button>:<Button type="submit" variant="outline" disabled={!address.trim()||!workspace.trim()}>连接</Button>}
 </form>}
 {error&&<span role="alert">{error}</span>}</section>
}
export function LeaveRemote(){return <Button variant="outline" onClick={disconnect}>{import.meta.env.MODE==='web'?'断开连接':'返回本地'}</Button>}
