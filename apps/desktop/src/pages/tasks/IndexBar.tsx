import {useEffect,useLayoutEffect,useRef,useState,useSyncExternalStore} from 'react'
import {TaskDetails} from './TaskDetails'
import {type TodoItem} from '@/preview/kokonutui/ai-todo'
import {IndexActivity} from './IndexActivity'
import type {SetupActivity} from '../repositories/Setup'
export {IndexActivity} from './IndexActivity'
import type {Management} from '../../api/repositoryManagement'
import {ServiceError,type Service} from '../../api/contracts'
import {allowed,identity,phases,readJobs,terminal,type Job} from './jobs'
import {forgetTask,observeTask,resetInbox} from './Inbox'

type Props={activity?:SetupActivity;workspace:string;management?:Management;service:Service;release?:string}
type Entry={repository:string;job:Job;steps:TodoItem[];key:string}
type Action=(entry:Entry)=>void
function entry(repository:string,job:Job):Entry{
  const key=JSON.stringify([repository,job.id])
  const history=job.history??[job.phase]
  const steps:TodoItem[]=history.filter(phase=>!terminal(phase)).map(phase=>({
    id:phase,content:phases[phase],status:phase===job.phase?(phase==='queued'?'pending':'in_progress'):'completed'
  }))
  if(job.phase==='failed'||job.phase==='cancelled')steps.pop()
  return {repository,job,key,steps}
}
const weight=(item:Entry)=>item.job.phase==='failed'||item.job.phase==='cancelled'?1:terminal(item.job.phase)?2:0
export function IndexBar(props:Props){
  const {workspace,management}=props
  const revoked=useSyncExternalStore(listener=>{
    management?.grant.addEventListener('abort',listener)
    return ()=>management?.grant.removeEventListener('abort',listener)
  },()=>management?.grant.aborted??false)
  const [expanded,expand]=useState(false)
  const [rows,setRows]=useState<Entry[]>([])
  const [focus,select]=useState('')
  const [issue,report]=useState('')
  const [pending,wait]=useState('')
  const [retired,retire]=useState(new Set<string>())
  const act=useRef<Action>(()=>{})
  const enabled=!!management?.task&&management.workspace===workspace&&!revoked
  useLayoutEffect(()=>{
    setRows([]);report('');wait('');retire(new Set());select('')
    return resetInbox
  },[workspace,management,revoked])
  useEffect(()=>{
    const port=management?.task
    if(!management||!port||!enabled)return
    const controller=new AbortController()
    const {signal}=controller
    let timer:number|undefined
    let running=false
    let again=false
    let writing=false
    let actionError=''
    let pollEnd:Promise<void>|undefined
    const cache=new Map<string,Entry>()
    const sent=new Set<string>()
    const stop=()=>{
      controller.abort()
      window.clearTimeout(timer)
      window.removeEventListener('triai:index-activity',wake)
      act.current=()=>{}
    }
    const wake=()=>{
      window.clearTimeout(timer)
      if(running||writing){again=true;return}
      pollEnd=poll()
    }
    const display=(row:Entry)=>{
      if(signal.aborted||cache.get(row.repository)!==row)return
      select(row.key);expand(true)
    }
    const update=(repository:string,job?:Job)=>{
      const prior=cache.get(repository)
      if(prior?.job===job)return
      if(prior){
        forgetTask(prior.key)
        if(prior.job.id!==job?.id){
          sent.delete(prior.key+':retry');sent.delete(prior.key+':cancel')
        }
      }
      if(!job){cache.delete(repository);return}
      const next=entry(repository,job)
      cache.set(repository,next)
      if(job.phase==='failed'||(job.phase==='completed'&&prior)){
        const failed=job.phase==='failed'
        observeTask(next.key,failed?'fail':'sync',failed?'索引没建好':'索引已更新',{
          open:()=>display(next),
          retry:failed?()=>{display(next);act.current(next)}:undefined,
        },repository,job.revision)
      }
    }
    async function poll(){
      if(signal.aborted)return
      running=true
      let busy=false
      try{
        for(const repository of management!.repositories){
          // Prioritise a user action over polling the remaining repositories.
          if(writing)break
          signal.throwIfAborted()
          const previous=cache.get(repository)
          const {jobs}=await readJobs(port!,{workspace,repository},signal,previous?[previous.job]:[],1)
          signal.throwIfAborted()
          update(repository,jobs[0])
        }
        const next=[...cache.values()].sort((a,b)=>weight(a)-weight(b))
        busy=next.some(row=>!terminal(row.job.phase))
        setRows(old=>old.length===next.length&&next.every((row,i)=>row===old[i])?old:next)
        report(actionError)
      }catch(error){
        if(signal.aborted)return
        if(error instanceof ServiceError&&(error.code==='FORBIDDEN'||error.code==='UNAUTHORIZED')){
          cache.clear();setRows([]);resetInbox();stop()
        }
        report('索引状态不可用')
      }finally{
        running=false
        if(!signal.aborted&&!writing){
          timer=window.setTimeout(wake,again?0:busy?1600:15000)
          again=false
        }
      }
    }
    act.current=async row=>{
      const {job,repository,key}=row
      const action=allowed(job.phase)
      const mark=key+':'+action
      if(!action||writing||signal.aborted||cache.get(repository)!==row||sent.has(mark))return
      writing=true
      window.clearTimeout(timer)
      wait(key)
      actionError='';report('')
      try{
        if(running)await pollEnd
        signal.throwIfAborted()
        if(cache.get(repository)!==row)throw new ServiceError('STALE_PARENT')
        const scope={workspace,repository}
        // Re-read the handle immediately before acting. A notification can
        // outlive a retry from the CLI or another view of this workspace.
        const {jobs}=await readJobs(port,scope,signal,[job],1)
        signal.throwIfAborted()
        if(jobs[0]?.id!==job.id||allowed(jobs[0].phase)!==action)throw new ServiceError('STALE_PARENT')
        sent.add(mark);retire(new Set(sent))
        const args={...scope,job_id:job.id}
        if(action==='cancel'){
          const reply=await port('job_cancel',args,signal)
          if(!reply.cancelled)actionError='当前阶段无法取消'
        }else{
          const {job_id}=await port('job_retry',args,signal)
          signal.throwIfAborted()
          const before=identity(job.id),after=identity(job_id)
          if(before.epoch!==after.epoch||after.serial<=before.serial)throw new ServiceError('BAD_FRAME')
          select(JSON.stringify([repository,job_id]))
          forgetTask(key)
        }
      }catch(error){
        actionError=error instanceof ServiceError&&error.code==='STALE_PARENT'?'任务已变化':action==='retry'?'重试未确认':'取消未确认'
      }finally{
        writing=false
        if(!signal.aborted){wait('');report(actionError);wake()}
      }
    }
    window.addEventListener('triai:index-activity',wake)
    management.grant.addEventListener('abort',stop,{once:true})
    wake()
    return ()=>{stop();management.grant.removeEventListener('abort',stop)}
  },[management,workspace,enabled])
  const active=rows.filter(x=>!terminal(x.job.phase))
  const failed=rows.filter(x=>x.job.phase==='failed')
  const done=rows.filter(x=>x.job.phase==='completed')
  const first=active[0]
  const incoming=props.activity
  const setup=incoming?.text&&(incoming.running||incoming.error||!first&&!failed.length&&!rows.length&&!issue)
  const activity=setup?incoming:{
    text:first?first.repository+' · '+phases[first.job.phase]:issue||(rows[0]?rows[0].repository+' · '+phases[rows[0].job.phase]:'后台任务'),
    running:!!first,error:!!issue||!!failed.length,
  }
  return <IndexActivity activity={activity} expanded={expanded} onExpand={expand}
    workspace={workspace} setup={incoming??null} active={setup?0:active.length}
    cancelled={rows.filter(x=>x.job.phase==='cancelled').length} failed={failed.length} completed={done.length} total={enabled?rows.length:undefined}>
    {issue&&<small className="bad" role="alert">{issue}</small>}
    {rows.length?<TaskDetails focus={focus} onSelect={select} tasks={rows.map(row=>{
      const action=allowed(row.job.phase)
      return {key:row.key,label:row.repository,revision:row.job.revision,phase:phases[row.job.phase],
        error:row.job.phase==='failed'?'索引没建好':undefined,steps:row.steps,action,
        disabled:!!pending||retired.has(row.key+':'+action),execute:()=>act.current(row)}
    })}/>:!issue&&!activity.detail&&<small>{activity.text==='后台任务'?'暂无任务':activity.text}</small>}
  </IndexActivity>
}
