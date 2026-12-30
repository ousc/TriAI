import {useState,useSyncExternalStore} from 'react'
import {CheckCheck,CheckCircle2,AlertCircle,RefreshCw,CalendarClock,ShieldCheck,ChevronRight,Settings2} from 'lucide-react'
import {Button} from '@/preview/ui/button'
import EmptyState from '@/components/kokonutui/empty-state'
import {motion} from 'motion/react'
import './inbox.css'

type Kind='fail'|'sync'|'plan'|'access'
type Item={id:string;kind:Kind;text:string;time:number;read:boolean;name?:string;revision?:string}
type Target={open:()=>void;retry?:()=>void}
const listeners=new Set<()=>void>()
const targets=new Map<string,Target>()
let items:Item[]=[]
const snapshot=()=>items
function subscribe(listener:()=>void){listeners.add(listener);return ()=>{listeners.delete(listener)}}
function put(next:Item[]){items=next;for(const listener of listeners)listener()}
export function useUnread(){
 return useSyncExternalStore(subscribe,snapshot).reduce((n,item)=>n+Number(!item.read),0)
}
const key='triai:failure-alerts'
let preference=true
try{preference=localStorage.getItem(key)!=='off'}catch{/* use the window preference */}
export const failureAlerts=()=>preference
export function setFailureAlerts(enabled:boolean){
 preference=enabled
 try{localStorage.setItem(key,enabled?'on':'off')}catch{/* session only */}
}
export function resetInbox(){
 targets.clear()
 if(items.length)put([])
}
export function notify(kind:'access'|'plan',text:string){
 put([{kind,text,id:crypto.randomUUID(),time:Date.now(),read:false},...items])
}
// Bind actions only while the matching capability and task handle remain live.
// No repository names, job IDs, or event contents go into browser storage.
export function observeTask(id:string,kind:'fail'|'sync',text:string,target:Target,name?:string,revision?:string){
 if(kind==='fail'&&!failureAlerts())return
 targets.set(id,target)
 if(items.some(item=>item.id===id))return
 put([{id,kind,text,name,revision,time:Date.now(),read:false},...items])
}
export function forgetTask(id:string){
 if(targets.delete(id))put([...items])
}
function mark(id?:string){
 put(items.map(n=>!id||id===n.id?{...n,read:true}:n))
}
export function Inbox({openSettings,openRepos,openAgents,openSchedule}:{openSettings:()=>void;openRepos:()=>void;openAgents?:()=>void;openSchedule?:()=>void}){
 const entries=useSyncExternalStore(subscribe,snapshot)
 const [unread,filter]=useState(false)
 const shown=entries.filter(x=>!unread||!x.read)
 return <div className="tri-inbox">
 <div className="head"><h1>通知</h1><div className="flex gap-2">
 <Button variant="ghost" size="sm" disabled={!entries.some(n=>!n.read)} onClick={()=>mark()}><CheckCheck/>全部已读</Button>
 <Button variant="ghost" size="icon" aria-label="通知设置" onClick={openSettings}><Settings2/></Button></div></div>
 <div className="flex gap-1 my-4">{['全部','未读'].map((t,i)=><Button size="sm" variant={!!i===unread?'secondary':'ghost'} key={t} onClick={()=>filter(!!i)}>{t}</Button>)}</div>
 {!shown.length&&<EmptyState title={unread?'暂无未读通知':'暂无通知'} description=""/>}
 {shown.map(n=>{
 const Icon={fail:AlertCircle,sync:CheckCircle2,plan:CalendarClock,access:ShieldCheck}[n.kind]
 const inspect=()=>{mark(n.id);const action=targets.get(n.id)?.open;if(action)action();else if(n.kind==='access')(openAgents??openSettings)();else if(n.kind==='plan')(openSchedule??openRepos)();else openRepos()}
 return <motion.div key={n.id} layout="position" initial={{opacity:0,y:4}} animate={{opacity:1,y:0}} className="inbox-line" data-read={n.read}>
 <Button variant="ghost" className="inbox-open" onClick={inspect}>
 <Icon className={n.kind==='fail'?'text-orange-600':'text-slate-500'}/>
 <span><strong>{n.name||n.text}</strong><small>{n.name?[n.revision,n.text].filter(Boolean).join(' · '):'工作区'}</small></span>
 <time>{new Date(n.time).toLocaleTimeString('zh-CN',{hour:'2-digit',minute:'2-digit'})}</time><ChevronRight/></Button>
 {targets.get(n.id)?.retry&&<Button variant="outline" size="sm" onClick={()=>{mark(n.id);targets.get(n.id)?.retry?.()}}><RefreshCw/>重试</Button>}
 </motion.div>
 })}
 </div>
}
