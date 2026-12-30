import {useEffect,useState,useSyncExternalStore} from 'react'
import {ShieldCheck,ShieldAlert} from 'lucide-react'
import {Dialog,DialogContent,DialogTitle,DialogDescription,DialogFooter} from '@/preview/ui/dialog'
import {Select,SelectTrigger,SelectContent,SelectValue,SelectItem} from '@/preview/ui/select'
import {Button} from '@/preview/ui/button'
import {nativeBridge} from '../../api/native'
import {notify} from '../tasks/Inbox'

export const full='完全信任'
type TrustProps = {
 label:string;scope:string;value:string;onChange:(value:string)=>void
 options?:string[];agent?:string;chat?:boolean;disabled?:boolean
}
export function Trust(props:TrustProps) {
 return <TrustSelector key={JSON.stringify([props.scope,props.agent])} {...props}/>
}
function TrustSelector({label,scope,value,onChange,options=['逐个授权','每次询问'],agent='',chat=false,disabled=false}:TrustProps){
 const [pending,set]=useState(false)
 const preferred=useAgentAccess(chat&&agent?agent:'default')
 const choices=chat&&preferred===full?[full,...options]:[...options,full]
 useEffect(()=>{if(disabled)set(false)},[disabled])
 const Icon=value===full?ShieldAlert:ShieldCheck
 return <>
 <Select disabled={disabled} value={value} onValueChange={v=>v===full?set(true):onChange(v)}>
   <SelectTrigger aria-label={label} className={chat?'trust-chat':''} data-trusted={value===full}><Icon size={14}/><SelectValue/></SelectTrigger>
   <SelectContent>{choices.map(v=><SelectItem key={v} value={v}>{v}</SelectItem>)}</SelectContent>
 </Select>
 <Dialog open={pending} onOpenChange={set}><DialogContent className="sm:max-w-md" onOpenAutoFocus={e=>{e.preventDefault();(e.currentTarget as HTMLElement).querySelector<HTMLButtonElement>('[data-cancel]')?.focus()}}>
 <DialogTitle className="flex items-center gap-2"><ShieldAlert size={19}/>确认完全信任</DialogTitle>
 <DialogDescription>{scope}</DialogDescription>
 <div className="text-sm leading-6">{chat?'助手可直接修改文件、执行命令和访问网络，操作前不再逐项询问。':agent?'该 Agent 的授权菜单会优先显示完全信任。仅在对话中选择并确认后生效。':'新 Agent 的授权菜单会优先显示完全信任。仅在对话中选择并确认后生效。'}</div>
 <DialogFooter><Button variant="outline" data-cancel onClick={()=>set(false)}>取消</Button><Button variant="destructive" onClick={()=>{if(!disabled){set(false);onChange(full)}}}>确认完全信任</Button></DialogFooter>
 </DialogContent></Dialog></>
}

const changeEvent='triai:agent-access'
const subscribe=(cb:()=>void)=>{
 window.addEventListener(changeEvent,cb)
 window.addEventListener('storage',cb)
 return ()=>{window.removeEventListener(changeEvent,cb);window.removeEventListener('storage',cb)}
}
const preferenceKey=(target:string)=>JSON.stringify(['triai.agent-access.v1',nativeBridge()?.workspace??null,target])
function read(target:string):string{
 try {
   const value=localStorage.getItem(preferenceKey(target))
   if(value===full||value==='逐个授权'||value==='每次询问')return value
 } catch {return '每次询问'}
 return target==='default'?'逐个授权':read('default')
}
// A preferred access mode never substitutes for a native session grant.
export function useAgentAccess(target:string){
 return useSyncExternalStore(subscribe,()=>read(target))
}
export function AccessChoice({agent='default'}:{agent?:'codex'|'claude'|'default'}){
 const value=useAgentAccess(agent)
 const [error,setError]=useState(false)
 const name=agent==='default'?'新 Agent':agent==='codex'?'Codex':'Claude Code'
 const label=agent==='default'?'新 Agent 授权':'Agent 授权'
 const scopeKey=preferenceKey(agent)
 function save(next:string){
  try{
   if(scopeKey!==preferenceKey(agent))throw Error()
   localStorage.setItem(scopeKey,next)
   if(localStorage.getItem(scopeKey)!==next)throw Error()
  }catch{setError(true);return}
  setError(false)
  window.dispatchEvent(new Event(changeEvent))
  notify('access',name+' · 授权偏好已更新')
 }
 return <div className="preferences-row">
   <span>{agent==='default'?label:'操作权限'}</span>
   <Trust key={scopeKey} label={label} agent={agent==='default'?'':agent}
    scope={'当前工作区 · '+name} value={value} onChange={save}/>
   {error&&<span role="alert">授权偏好保存失败</span>}
 </div>
}
