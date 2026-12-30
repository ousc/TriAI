import {useEffect,useRef,useState} from 'react'
import {CalendarClock,RefreshCw} from 'lucide-react'
import WheelPicker,{type WheelColumn} from '@/components/kokonutui/wheel-picker'
import {Button} from '@/preview/ui/button'
import {Dialog,DialogContent,DialogFooter,DialogTitle} from '@/preview/ui/dialog'
import {Select,SelectContent,SelectItem,SelectTrigger,SelectValue} from '@/preview/ui/select'
import {nextLabel} from '../pages/repositories/ScheduleInterval'
import {repositoryKey} from './local'

type Target={name:string;url?:string;branch:string}
type Plan=Target&{time?:string;next?:number;status?:'running'|'done'|'failed';step?:string;error?:string;commit?:string}
type Command={op:'list'}|({op:'run'|'save'|'remove';time?:string}&Target)
const id=(target:Target)=>JSON.stringify([repositoryKey(target),target.branch])
const columns:WheelColumn[]=['时','分'].map((label,i)=>({
  label,id:i?'minute':'hour',loop:true,className:'w-20',
  options:Array.from({length:i?60:24},(_,n)=>{
    const value=String(n).padStart(2,'0')
    return {value,label:value}
  })
}))
function message(code?:string){
  const errors:Record<string,string>={
    STALE:'仓库版本已变化，请刷新',STORAGE_UNAVAILABLE:'仓库缓存目录不可用',
    NO_ORIGIN:'仓库没有可同步的远程地址',FETCH_FAILED:'拉取失败，请检查网络和仓库权限',
    BAD_BRANCH:'远程仓库没有该分支',BUSY:'仓库正在同步',BUILD:'索引构建失败',
    NO_SOURCES:'该提交没有可收录的文本文件',FORBIDDEN:'仓库副本已失效',
  }
  return errors[code??'']??'未能完成同步，请稍后重试'
}

export function RepositorySync({targets,detail=false,updated}:{
  targets:Target[];detail?:boolean;updated:(target:Target,commit?:string)=>Promise<void>
}){
  const [plans,setPlans]=useState<Map<string,Plan>>(new Map())
  const [editor,edit]=useState<{key:string;time:string}>()
  const [loaded,ready]=useState(false)
  const [busy,wait]=useState(false)
  const [failure,warn]=useState('')
  const version=useRef(0)
  const last=useRef(new Map<string,Plan>())
  const latest=useRef({targets,updated})
  latest.current={targets,updated}
  const timer=useRef<number|undefined>(undefined)
  async function request(command:Command){
    const ticket=++version.current
    window.clearTimeout(timer.current)
    const changing=command.op!=='list'
    if(changing){wait(true);warn('')}
    try{
      const res=await fetch('/__triai/sync',{method:'POST',credentials:'same-origin',redirect:'error',cache:'no-store',
        headers:{'Content-Type':'application/json','x-triai-dev':'1'},body:JSON.stringify(command)})
      const data=await res.json()
      if(ticket!==version.current)return
      if(!res.ok||!Array.isArray(data.result))throw Error(data.error||'UNAVAILABLE')
      if(command.op==='run')window.dispatchEvent(new Event('triai:index-activity'))
      const next=new Map<string,Plan>()
      for(const plan of data.result as Plan[])next.set(id(plan),plan)
      const {targets,updated}=latest.current
      const previous=last.current
      last.current=next
      setPlans(next)
      ready(true)
      warn('')
      if(command.op==='save'||command.op==='remove')edit(undefined)
      let delay=Infinity
      for(const target of targets){
        const key=id(target),plan=next.get(key),old=previous.get(key)
        if(!plan)continue
        if(plan.status==='running')delay=Math.min(delay,900)
        else if(plan.time&&plan.next)delay=Math.min(delay,Math.max(1500,plan.next-Date.now()+500),60000)
        if((plan.status==='done'||plan.status==='failed')&&
            (old?.status==='running'||(old&&plan.commit!==old.commit)||(command.op==='run'&&key===id(command)))){
          await updated(target,plan.status==='done'?plan.commit:undefined)
          if(ticket!==version.current)return
        }
      }
      if(Number.isFinite(delay))timer.current=window.setTimeout(()=>void request({op:'list'}),delay)
    }catch(error){
      if(ticket===version.current)warn(changing?message(error instanceof Error?error.message:''):'未能读取同步计划')
    }finally{
      if(ticket===version.current)wait(false)
    }
  }
  useEffect(()=>{
    void request({op:'list'})
    return ()=>{version.current++;window.clearTimeout(timer.current)}
  },[])
  function change(target:Target){
    warn('')
    edit({key:id(target),time:plans.get(id(target))?.time??'09:00'})
  }
  function controls(target:Target){
    const plan=plans.get(id(target)),running=plan?.status==='running'
    return <>
      {plan?.status==='failed'&&<small role="alert">{message(plan.error)}</small>}
      <Button variant="outline" disabled={busy||!loaded} onClick={()=>change(target)}>
        <CalendarClock/>{plan?.time?'每日 '+plan.time+' · 编辑':'添加计划'}
      </Button>
      <Button variant="outline" disabled={busy||running}
        onClick={()=>void request({op:'run',name:target.name,url:target.url,branch:target.branch})}>
        <RefreshCw className={running?'motion-safe:animate-spin':''}/>{running?'同步中':'同步'}
      </Button>
    </>
  }
  const current=targets.find(t=>id(t)===editor?.key)
  const [hour,minute]=editor?.time.split(':')??[]
  const active=targets.filter(t=>plans.get(id(t))?.time)
  const available=targets.find(t=>!plans.get(id(t))?.time)
  if(!loaded&&!failure&&!detail)return <p role="status">正在读取同步计划…</p>
  return <>
    {failure&&!editor&&<Button variant="ghost" disabled={busy} onClick={()=>{warn('');void request({op:'list'})}}>
      {failure}<RefreshCw/></Button>}
    {detail?controls(targets[0]):loaded&&<>
      <div className="catalog-top">
        <h1>同步计划</h1>
        <div className="catalog-actions">
          {available&&<Button disabled={busy} onClick={()=>change(available)}><CalendarClock/>添加计划</Button>}
        </div>
      </div>
      {!active.length&&<small role="status">暂无同步计划</small>}
      {active.map(target=>{
        const plan=plans.get(id(target))!
        return <div className="plan-row" key={id(target)}>
          <div className="mr-auto min-w-0 grow break-all"><strong>{target.name} · {target.branch}</strong>
            {plan.next&&<small className="block text-muted-foreground">下次同步 {nextLabel(plan.next)}</small>}
          </div>
          {controls(target)}
        </div>
      })}
    </>}
    {editor&&current&&<Dialog open onOpenChange={open=>{if(!open&&!busy){edit(undefined);warn('')}}}>
      <DialogContent className="sm:max-w-sm p-6" aria-describedby={undefined} showCloseButton={!busy}>
        <DialogTitle>定时同步</DialogTitle>
        {detail?<div>{current.name} · {current.branch}</div>:<Select value={editor.key}
          onValueChange={key=>{const next=targets.find(t=>id(t)===key);if(next)change(next)}}>
          <SelectTrigger aria-label="仓库与分支"><SelectValue/></SelectTrigger>
          <SelectContent>{targets.map(t=><SelectItem key={id(t)} value={id(t)}>{t.name} · {t.branch}</SelectItem>)}</SelectContent>
        </Select>}
        <strong className="text-center">每日 {editor.time}</strong>
        <WheelPicker key={editor.key} columns={columns} value={{hour,minute}} label="每日同步时间"
          onValueChange={v=>edit({...editor,time:v.hour+':'+v.minute})}/>
        {failure&&<small role="alert">{failure}</small>}
        <DialogFooter>
          {plans.get(editor.key)?.time&&<Button variant="destructive" disabled={busy} onClick={()=>void request({
            op:'remove',name:current.name,url:current.url,branch:current.branch,
          })}>删除计划</Button>}
          <Button variant="ghost" disabled={busy} onClick={()=>{edit(undefined);warn('')}}>取消</Button>
          <Button disabled={busy} onClick={()=>void request({
            op:'save',name:current.name,url:current.url,branch:current.branch,time:editor.time,
          })}>保存计划</Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>}
  </>
}
