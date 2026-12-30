import {Button as UiButton} from '../../components/ui/Button'
import {Disclosure} from '../../components/ui/Disclosure'
import { useEffect, useRef, useState } from 'react'
import { ServiceError, type Release } from '../../api/contracts'
import { Feedback } from '../../ui/feedback/Feedback'
import { Notice } from '../../ui/Controls'
import { EmptyTasks } from './EmptyTasks'
import { activityStream } from '../../state/activity'

const states={queued:'排队中',running:'执行中',failed:'失败',cancelled:'已取消',published:'已发布',empty:'完成无结果',partial:'部分失败'}
type Action='cancel'|'retry'
export type Task = {
  id:string; target:string; stage:string; status:keyof typeof states; diagnostics:readonly string[]
  allowed:readonly Action[]; previous?:string; published?:string
}
export type Snapshot = Release & {sequence:string; generation?:string; target:string; tasks:readonly Task[]}
export type TasksHost = {
  // Complete snapshots with a workspace-wide monotonic sequence across reconnects.
  subscribe:(context:Release,update:(snapshot:Snapshot)=>void,disconnect:()=>void,signal:AbortSignal)=>void
  read?:(context:Release,signal:AbortSignal)=>Promise<Snapshot>
  request?:(input:Release & {id:string;target:string;sequence:string;action:Action},signal:AbortSignal)=>Promise<void>
}
export function TasksPage({context,host,selection}:{context:Release;host:TasksHost;selection?:string}) {
  const [data,setData]=useState<Snapshot>()
  const [offline,setOffline]=useState(false)
  const [syncing,setSyncing]=useState(false)
  const [denied,setDenied]=useState(false)
  const deny=useRef<(()=>void)|null>(null)
  const reconnect=useRef<(()=>void)|null>(null)
  const [error,setError]=useState(false)
  const [waiting,setWaiting]=useState<{id:string;action:Action}>()
  const active=useRef<AbortController|null>(null)
  const latest=useRef<Snapshot|undefined>(undefined)
  useEffect(()=>{
    setOffline(false)
    setDenied(false)
    setSyncing(false)
    setError(false)
    setWaiting(undefined)
    latest.current=undefined
    setData(undefined)
    function disconnect() {
      latest.current=undefined
      setSyncing(false)
      setOffline(true)
      active.current?.abort();active.current=null;setWaiting(undefined)
    }
    function update(snapshot:Snapshot) {
      setOffline(false)
      setSyncing(false)
      latest.current=snapshot
      setData(snapshot)
      setWaiting(pending=>{
        if (!pending) return
        const task=snapshot.tasks.find(t=>t.id===pending.id)
        if (!task || !task.allowed.includes(pending.action) ||
          (pending.action==='retry' && snapshot.tasks.some(t=>t.previous===pending.id))) return
        return pending
      })
    }
    function reject() {
      disconnect()
      stream.close()
      setData(undefined)
      setDenied(true)
    }
    const stream=activityStream<Snapshot>(context,host,update,disconnect,reject)
    deny.current=reject
    reconnect.current=()=>{setSyncing(true);stream.connect()}
    stream.connect()
    return ()=>{deny.current=null;reconnect.current=null;stream.close();active.current?.abort();active.current=null}
  },[host,context.workspace,context.release])

  async function request(task:Task,action:Action) {
    if (!data || data!==latest.current || offline || waiting || active.current || !host.request ||
      !task.allowed.includes(action)) return
    const controller=new AbortController()
    active.current=controller
    setWaiting({id:task.id,action});setError(false)
    try {
      await host.request({...context,id:task.id,target:task.target,sequence:data.sequence,action},controller.signal)
      // Acceptance is not completion. Only a subsequent service snapshot can
      // change the state or identify a retry's new task.
    } catch (error) {
      if (controller.signal.aborted) return
      if (error instanceof ServiceError && (error.code==='FORBIDDEN'||error.code==='UNAUTHORIZED')) deny.current?.()
      else {setWaiting(undefined);setError(true)}
    } finally {
      if (active.current===controller) active.current=null
    }
  }
  if (denied) return <Feedback code="FORBIDDEN"/>
  return <div className="aux">
    <p>当前可查发布 · {context.release}</p>
    {syncing ? <Notice>正在核对状态…</Notice> : offline && <div className="aux-line"><Notice tone="error">{data?'连接中断 · 上次记录':'连接中断'}</Notice>
      <UiButton onClick={()=>reconnect.current?.()}>重新连接</UiButton></div>}
    {error && <Notice tone="error">操作失败</Notice>}
    {!data && !offline && !syncing && <Notice>加载中…</Notice>}
    {data && <>
      <h2>目标修订 · {data.target}</h2>
      {!data.tasks.length && !syncing && !offline && <EmptyTasks/>}
      {data.tasks.map(task=><article key={task.id} className="aux-card">
        <strong>{task.id} · {task.target} · {task.stage} · {states[task.status]}</strong>
        {task.previous && <p>前序任务 · {task.previous}</p>}
        {task.status==='published' && task.published && <p>发布结果 · {task.published}</p>}
        {task.diagnostics.length>0 && <Disclosure defaultOpen={task.id===selection} label="任务诊断">
          {task.diagnostics.map((message,i)=><p key={i}>{message}</p>)}</Disclosure>}
        {waiting?.id===task.id && <p role="status">{waiting.action==='cancel'?'等待取消确认':'等待重试确认'}</p>}
        {host.request && task.allowed.map(action=><UiButton key={action} disabled={!!waiting||offline}
          onClick={()=>void request(task,action)}>{action==='cancel'?'取消任务':'重试任务'}</UiButton>)}
      </article>)}
    </>}
  </div>
}
