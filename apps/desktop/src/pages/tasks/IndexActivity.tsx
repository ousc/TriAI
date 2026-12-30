import {useEffect,useRef,useState,type ReactNode} from 'react'
import * as Popover from '@radix-ui/react-popover'
import {ChevronUp,CircleCheck,RefreshCw,X} from 'lucide-react'
import {Button} from '@/preview/ui/button'
import type {SetupActivity} from '../repositories/Setup'
import {forgetTask,observeTask,resetInbox} from './Inbox'
import './activity.css'

export function IndexActivity({activity,children,expanded,onExpand,active=0,cancelled=0,failed=0,completed,total,
  setup=activity,workspace}:{
  activity:SetupActivity;children?:ReactNode;expanded?:boolean;onExpand?:(expanded:boolean)=>void
  active?:number;cancelled?:number;failed?:number;completed?:number;total?:number;setup?:SetupActivity|null;workspace?:string
}){
  const [local,setLocal]=useState(false)
  const open=expanded??local
  const change=onExpand??setLocal
  const control=useRef(change)
  control.current=change
  const state=setup?.error?'fail':setup?.done?'sync':undefined
  const label=setup?.text
  useEffect(()=>{
    if(!workspace)return resetInbox
  },[workspace])
  useEffect(()=>{
    if(!state||!label)return
    const id=crypto.randomUUID()
    observeTask(id,state,label,{open:()=>control.current(true)})
    return ()=>forgetTask(id)
  },[state,label])
  if(activity.tasks){
    ({active,failed,cancelled,completed,total}=activity.tasks)
  }
  const text=activity.text||'后台任务'
  const hasTasks=!!(active||cancelled||failed||activity.running||activity.error)
  useEffect(()=>{
    if(!hasTasks&&open)control.current(false)
  },[hasTasks,open])
  return <footer className="index-bar">
    <span className="index-ready">就绪</span>
    <div className="grow"/>
    {hasTasks&&<Popover.Root open={open} onOpenChange={change}>
      <Popover.Trigger asChild>
        <Button className="taskTrigger" type="button" variant="ghost" size="sm" aria-label={text}>
          {activity.error?<X/>:cancelled&&!activity.running?<X/>:activity.running?<RefreshCw className="motion-safe:animate-spin"/>:<CircleCheck/>}
          <span className={activity.error&&!failed?'bad':''}>{active>1?text+' · '+active+' 项':text}</span>
          {activity.running&&<span className="meter" role="progressbar" aria-label="索引更新"
            aria-valuetext={text}><i/></span>}
          {!!failed&&<span className="bad">{failed} 项失败</span>}
          <ChevronUp/>
        </Button>
      </Popover.Trigger>
      <Popover.Portal>
        <Popover.Content className="index-popover" align="end" side="top" sideOffset={7}
          collisionPadding={10} aria-label="索引活动">
          <h2>后台任务{total!==undefined&&<small>{completed} / {total}</small>}
            <Popover.Close asChild><Button variant="ghost" size="icon-xs" aria-label="关闭"><X/></Button></Popover.Close>
          </h2>
          {activity.detail??(!children&&<small role="status">{activity.text||'暂无任务'}</small>)}
          {children}
        </Popover.Content>
      </Popover.Portal>
    </Popover.Root>}
  </footer>
}
