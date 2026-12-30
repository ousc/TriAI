import {Button as UiButton} from '../../components/ui/Button'
import AITodo, {type TodoStatus} from '@/components/kokonutui/ai-todo'
import AppleActivityCard from '@/components/kokonutui/apple-activity-card'
import IndexPlan from '@/components/kokonutui/ai-plan'
import {AnalysisRun} from '@/components/kokonutui/ai-code-run'
import {Disclosure} from '@/components/ui/Disclosure'
import { Select } from '@/components/ui/Select'
import {useCallback,useLayoutEffect,useRef,useState,useSyncExternalStore} from 'react'
import {ServiceError,type Service} from '../../api/contracts'
import type {JobPort,Management} from '../../api/repositoryManagement'
import {Notice} from '../../ui/Controls'
import {EmptyTasks} from './EmptyTasks'
import {Announcement} from '../../ui/accessibility/Reading'
import {PublishedRelease} from './PublishedRelease'
import {allowed,identity,phases,readJobs,terminal,type Job,type JobAction} from './jobs'

function todoStatus(phase:Job['phase']):TodoStatus{
  switch(phase){
    case 'queued':return 'pending'
    case 'failed':case 'cancelled':case 'completed':return phase
    default:return 'in_progress'
  }
}

type Pending={id:string;action:JobAction;successor?:string}
type Listing={jobs:Job[];total:number}
function TaskBreakdown({jobs,total}:Listing){
  const target=jobs.length
  if(!target)return null
  let completed=0,queued=0,running=0,interrupted=0
  for(const {phase} of jobs){
    if(phase==='completed')completed++
    else if(phase==='queued')queued++
    else if(phase==='failed'||phase==='cancelled')interrupted++
    else running++
  }
  return <AppleActivityCard titleAs="h3"
    title={target<total?'已加载 '+target+' / '+total+' 项':'任务状态 · '+target+' 项'}
    activities={[
      {label:'已完成',color:'#74dfc4',colorEnd:'#2e9e99',size:132,current:completed,target,unit:'项'},
      {label:'执行中',color:'#ffd88c',colorEnd:'#da923d',size:104,current:running,target,unit:'项'},
      {label:'排队中',color:'#9ec6ff',colorEnd:'#678bdd',size:76,current:queued,target,unit:'项'},
      {label:'失败或取消',color:'#ffab98',colorEnd:'#d26a71',size:48,current:interrupted,target,unit:'项'},
    ]}/>
}
type Command={job:Job;action:JobAction}|'refresh'|'more'
type Cursor={jobs:Job[];pending?:Pending;sent?:Pending;links:Map<string,string>}
// BoundPage unmounts on a transport interruption. Keep the watermarks with
// the original private capability, never with a URL or a repository name alone.
type Session={key:number;selected?:string;cursors:Map<string,Cursor>}
const sessions=new WeakMap<Management,Session>()
let serial=0
function sessionFor(owner:Management){
  let session=sessions.get(owner)
  if(!session){
    session={key:++serial,cursors:new Map()}
    sessions.set(owner,session)
  }
  return session
}
type Scope={workspace:string;release?:string;service?:Service}
function Live({workspace,repository,port,grant,session,service,release}:Scope&{
  repository:string;port:JobPort;grant:AbortSignal;session:Session
}){
  const [listing,show]=useState<Listing>()
  const [selected,select]=useState<string|null>()
  const [offline,disconnect]=useState(false)
  const [busy,setBusy]=useState(false)
  const [waiting,setWaiting]=useState<Pending>()
  const [issue,report]=useState('')
  const [denied,deny]=useState(false)
  const [retired,retire]=useState<Pending>()
  const operate=useRef<(command:Command)=>void>(()=>{})
  const links=useRef(new Map<string,string>())
  useLayoutEffect(()=>{
    const scope={workspace,repository}
    const key=JSON.stringify([workspace,repository])
    const cursor:Cursor=session.cursors.get(key)??{jobs:[],links:new Map()}
    session.cursors.set(key,cursor)
    links.current=cursor.links
    let current:AbortController|undefined
    let timer:ReturnType<typeof setTimeout>|undefined
    let limit=12
    let delay=1500
    let previous=cursor.jobs
    let pending=cursor.pending
    let recovering=true
    let canAct=false
    function stop(){
      canAct=false
      operate.current=()=>{}
      clearTimeout(timer)
      current?.abort()
    }
    function schedule(){
      timer=setTimeout(()=>void refresh(),delay)
    }
    function refused(error:unknown){
      if(!(error instanceof ServiceError)||(error.code!=='FORBIDDEN'&&error.code!=='UNAUTHORIZED'))return false
      stop()
      session.cursors.clear()
      show(undefined)
      deny(true)
      return true
    }
    function wait(value?:Pending){
      pending=value
      cursor.pending=value
      setWaiting(value)
    }
    async function refresh(){
      if(grant.aborted)return
      clearTimeout(timer)
      current?.abort()
      const request=new AbortController()
      current=request
      try{
        const next=await readJobs(port,scope,request.signal,previous,limit,recovering)
        if(request.signal.aborted)return
        recovering=false
        previous=next.jobs
        cursor.jobs=previous
        const ids=new Set(previous.map(job=>job.id))
        for(const id of links.current.keys())if(!ids.has(id))links.current.delete(id)
        if(cursor.sent&&!ids.has(cursor.sent.id))cursor.sent=undefined
        retire(cursor.sent)
        if(pending){
          const old=previous.find(job=>job.id===pending!.id)
          if(pending.action==='cancel'){
            if(!old||terminal(old.phase)){
              if(old?.phase!=='cancelled')report('取消未确认')
              wait()
            }
          }else if(pending.successor){
            if(ids.has(pending.successor))links.current.set(pending.successor,pending.id)
            else report('未找到新任务')
            wait()
          }else{
            // The previous view closed before receiving a retry handle.
            // A newer job is not sufficient to infer a predecessor.
            report('重试未确认')
            wait()
          }
        }
        delay=1500
        canAct=true
        disconnect(false)
        setBusy(false)
        show(old=>old?.total===next.total&&old.jobs.length===next.jobs.length&&
          old.jobs.every((job,i)=>job===next.jobs[i])?old:next)
        schedule()
      }catch(error){
        if(request.signal.aborted)return
        canAct=false
        recovering=true
        if(refused(error))return
        if(error instanceof ServiceError&&error.code==='BUSY'){
          delay=Math.min(delay*2,12000)
          setBusy(true)
          schedule()
        }else{
          setBusy(false)
          disconnect(true)
          if(error instanceof ServiceError&&error.code==='UNAVAILABLE'){
            delay=Math.min(delay*2,12000)
            schedule()
          }
        }
      }
    }
    async function submit(command:Command){
      if(typeof command==='string'){
        if(command==='more')limit+=12
        await refresh()
        return
      }
      const {job,action}=command
      if(grant.aborted||!canAct||pending||previous[0]!==job||allowed(job.phase)!==action||
        (cursor.sent?.id===job.id&&cursor.sent.action===action))return
      canAct=false
      clearTimeout(timer)
      current?.abort()
      const request=new AbortController()
      current=request
      if(action==='retry')select(undefined)
      cursor.sent={id:job.id,action}
      wait(cursor.sent)
      report('')
      try{
        const args={...scope,job_id:job.id}
        if(action==='cancel'){
          const reply=await port('job_cancel',args,request.signal)
          if(request.signal.aborted)return
          if(!reply.cancelled){wait();report('当前阶段无法取消')}
        }else{
          const {job_id}=await port('job_retry',args,request.signal)
          if(request.signal.aborted)return
          const before=identity(job.id),after=identity(job_id)
          if(before.epoch!==after.epoch||after.serial<=before.serial)throw new ServiceError('BAD_FRAME')
          wait({id:job.id,action,successor:job_id})
        }
      }catch(error){
        if(request.signal.aborted)return
        wait()
        if(refused(error))return
        if(error instanceof ServiceError&&error.code==='STALE_PARENT'){
          report('任务或配置已变化，无法重试')
        }else report(action==='cancel'?'取消未确认':'重试未确认')
      }
      // Never replay a write, even after a lost acknowledgement.
      await refresh()
    }
    operate.current=command=>void submit(command)
    grant.addEventListener('abort',stop,{once:true})
    void refresh()
    return ()=>{grant.removeEventListener('abort',stop);stop()}
  },[workspace,repository,port,grant,session])
  const newest=listing?.jobs[0]
  const focused=selected===null?undefined:
    listing?.jobs.find(job=>job.id===selected)??listing?.jobs.find(job=>!terminal(job.phase))??newest
  if(denied)return <Notice tone="error">任务管理授权已撤销</Notice>
  return <div className="aux">
    {service&&<PublishedRelease workspace={workspace} release={release} service={service} grant={grant}
      checkpoint={newest&&terminal(newest.phase)?newest.id:undefined}/>}
    <Announcement text={newest?'最新任务 · 修订 '+newest.revision+' · '+phases[newest.phase]:''}/>
    {offline?<div className="aux-line"><Notice tone="error">实时任务暂不可用</Notice>
      <UiButton onClick={()=>operate.current('refresh')}>重新连接</UiButton></div>:
      busy?<Notice>服务忙，自动重试中…</Notice>:
      !listing?<Notice>加载中…</Notice>:!listing.total&&<EmptyTasks/>}
    {issue&&<Notice tone="error">{issue}</Notice>}
    {listing&&!offline&&<TaskBreakdown {...listing}/>}
    {listing&&listing.jobs.length>0&&<AITodo
      hasMore={listing.total>listing.jobs.length}
      title={listing.total>listing.jobs.length?'已加载的索引任务':'索引队列'}
      selected={focused?.id} onSelect={id=>select(id===focused?.id?null:id)}
      todos={listing.jobs.map(job=>{
        const action=job===newest?allowed(job.phase):undefined
        const submitted=retired?.id===job.id&&retired.action===action
        return {
          id:job.id,
          status:todoStatus(job.phase),
          content:'目标修订 · '+job.revision+' · '+phases[job.phase],
          action:action&&!submitted&&<UiButton type="button"
            disabled={!!waiting||offline||busy} onClick={()=>operate.current({job,action})}>
            {action==='cancel'?'取消任务':'重试任务'}
          </UiButton>,
          feedback:<>
            {waiting?.id===job.id&&<p role="status">{waiting.action==='cancel'?'等待取消确认':'等待重试确认'}</p>}
            {links.current.has(job.id)&&<p className="tri-todo-link" title={links.current.get(job.id)}>前序任务 · {links.current.get(job.id)}</p>}
          </>,
          details:<>
            <IndexPlan key={job.id} phase={job.phase}/>
            {job.phase==='analyzing'&&<AnalysisRun key={'analysis-'+job.id} repository={repository} revision={job.revision}/>}
            <Disclosure label="任务详情" lazy>
              <p>任务标识 · <code>{job.id}</code></p>
              <p>事件序号 · {job.sequence}{job.reset?' · 已同步最新状态':''}</p>
            </Disclosure>
          </>,
        }
      })}/>}
    {listing&&listing.total>listing.jobs.length&&<UiButton disabled={!!waiting||offline||busy}
      onClick={()=>operate.current('more')}>加载更早任务</UiButton>}
  </div>
}

export function ManagedTasks({management,workspace,service,release}:Scope&{management?:Management}){
  const subscribe=useCallback((listener:()=>void)=>{
    management?.grant.addEventListener('abort',listener)
    return ()=>management?.grant.removeEventListener('abort',listener)
  },[management])
  const revoked=useSyncExternalStore(subscribe,()=>!!management?.grant.aborted)
  useLayoutEffect(()=>{
    if(management&&revoked)sessions.delete(management)
  },[management,revoked])
  if(!management?.task||management.workspace!==workspace||revoked)return <Notice>
    {revoked?'任务管理授权已撤销':'此连接未开放实时任务'}
  </Notice>
  const session=sessionFor(management)
  return <Picker key={session.key} workspace={workspace} service={service} release={release}
    management={management} port={management.task} session={session}/>
}

function Picker({management,workspace,session,port,service,release}:Scope&{
  management:Management;port:JobPort;session:Session
}){
  const [chosen,choose]=useState(session.selected??'')
  const repository=management.repositories.includes(chosen)?chosen:management.repositories[0]
  return <div className="workspace-content">
    <div className="workspace-line"><h2>实时任务</h2>
      <label>任务仓库<Select aria-label="任务仓库" value={repository} onValueChange={nextValue=>{
        session.selected=nextValue
        choose(nextValue)
      }}>
        {management.repositories.map(id=><Select.Option key={id}>{id}</Select.Option>)}
      </Select></label>
    </div>
    <Live key={JSON.stringify([workspace,repository,release])} workspace={workspace} repository={repository}
      service={service} release={release} port={port} grant={management.grant} session={session}/>
  </div>
}
