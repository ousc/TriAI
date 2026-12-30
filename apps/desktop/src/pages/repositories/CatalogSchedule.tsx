import {createContext,useContext,useEffect,useRef,useState} from 'react'
import {Plus,RefreshCw,Timer} from 'lucide-react'
import {Button} from '@/preview/ui/button'
import {Dialog,DialogContent,DialogTitle} from '@/preview/ui/dialog'
import {Input} from '@/preview/ui/input'
import {Switch} from '@/preview/ui/switch'
import type {Management} from '@/api/repositoryManagement'
import {ScheduleInterval,duration,nextLabel,supported} from './ScheduleInterval'
import {RepositorySelection} from './RepositorySelection'
import type {Policy,SyncStatus} from './sync'
import {notify} from '../tasks/Inbox'

export const ScheduleHost=createContext<Management|undefined>(undefined)

type Props={page?:boolean;management?:Management;close:()=>void;start?:string[];sync?:boolean}
const planKey=(workspace:string,repository:string)=>JSON.stringify(['triai.sync.label',workspace,repository])
function savedTitle(status:SyncStatus){
  try{return localStorage.getItem(planKey(status.workspace,status.repository))||status.repository}
  catch{return status.repository}
}
function label(status?:SyncStatus){
  const current=status?.branches.find(b=>b.tracking===status.default_tracking)??status?.branches[0]
  return current?('branch' in current.selection?current.selection.branch:current.selection.commit.slice(0,7)):''
}
export function CatalogSchedule({page,management:provided,close,start,sync}:Props){
  const hostContext=useContext(ScheduleHost)
  const management=provided??hostContext
  const [snapshot,update]=useState<Map<string,SyncStatus>>(new Map())
  const [pending,busy]=useState(false)
  const [loading,load]=useState(true)
  const [needsRefresh,requireRefresh]=useState(false)
  const [message,report]=useState('')
  const [draft,edit]=useState(start)
  const [interval,when]=useState(3600)
  const [title,name]=useState('')
  const [current,select]=useState<SyncStatus>()
  const [revision,refresh]=useState(0)
  const signal=useRef<AbortSignal|undefined>(undefined)
  useEffect(()=>{
    if(!management||management.grant.aborted)return
    const host=management
    const controller=new AbortController()
    const stop=()=>controller.abort()
    const revoke=()=>{stop();busy(false);load(false);update(new Map());edit(undefined)}
    host.grant.addEventListener('abort',revoke,{once:true})
    signal.current=controller.signal
    busy(false)
    load(true)
    requireRefresh(false)
    report('')
    const states=new Map<string,SyncStatus>()
    void (async()=>{
      for(const repository of host.repositories){
        if(controller.signal.aborted)return
        try{
          const state=await host.request({action:'status',workspace:host.workspace,repository},controller.signal)
          states.set(repository,state)
        }catch{if(controller.signal.aborted)return}
      }
      if(controller.signal.aborted)return
      if(states.size!==host.repositories.length)report('部分仓库暂时无法读取同步状态')
      update(states)
      load(false)
    })()
    return ()=>{stop();host.grant.removeEventListener('abort',revoke)}
  },[management,revision])
  async function apply(ids:string[],policy?:Policy){
    const live=signal.current
    if(!live||live.aborted||!management||pending||loading||needsRefresh)return
    busy(true);report('')
    const failed:string[]=[]
    const next=new Map(snapshot)
    for(const repository of ids){
      if(live.aborted||management.grant.aborted)return
      const state=snapshot.get(repository)
      if(!state){failed.push(repository);continue}
      const target={workspace:management.workspace,repository,revision:state.revision}
      try{
        const result=await management.request(policy?{...target,action:'configure',...policy}:{...target,action:'sync'},live)
        if(live.aborted)return
        next.set(repository,result)
        const key=planKey(management.workspace,repository)
        if(policy){
          try{
            if(!policy.enabled)localStorage.removeItem(key)
            else if(draft&&title.trim())localStorage.setItem(key,title.trim())
          }catch{/* Names are local metadata. The active policy is authoritative. */}
        }
      }catch{failed.push(repository)}
    }
    if(live.aborted)return
    update(next)
    busy(false)
    if(ids.length>failed.length){
      if(policy)notify('plan','同步计划已更新')
      else window.dispatchEvent(new Event('triai:index-activity'))
    }
    if(failed.length){
      if(draft)edit(failed)
      requireRefresh(true)
      report(failed.length+' 个仓库未确认，请刷新状态')
      return
    }
    if(sync){close();return}
    report(policy?'已保存':'已提交同步')
    edit(undefined);select(undefined)
  }
  const choices=[...snapshot.values()].map(s=>({id:s.repository,name:s.repository,branch:label(s),url:''}))
  const active=[...snapshot.values()].filter(s=>s.enabled)
  const preview=!!draft&&draft.some(id=>snapshot.get(id)?.enabled&&current?.repository!==id)
  const content=<>
      {!management||management.grant.aborted?<p role="status">暂时无法连接仓库，请在仓库页检查同步状态。</p>:loading?<span role="status">正在读取同步计划…</span>:<>
        {message&&<div className="plan-actions" role="status"><span>{message}</span><Button variant="ghost" size="sm" disabled={pending} onClick={()=>{if(!sync)edit(undefined);select(undefined);refresh(i=>i+1)}}><RefreshCw/>刷新</Button></div>}
        {draft?<fieldset disabled={pending||needsRefresh} className="grid gap-4 min-w-0">
          {!sync&&<>
            <Input aria-label="计划名称" value={title} onChange={e=>name(e.currentTarget.value)} placeholder="计划名称"/>
            <ScheduleInterval seconds={interval} change={when} paused={!!current?.paused}/>
          </>}
          {current?<strong>{current.repository}</strong>:<RepositorySelection repositories={choices} selected={draft} onChange={edit}/>}
          {preview&&!sync&&<span role="status">所选仓库的原计划将被替换</span>}
          <div className="plan-actions">
            {current&&<Button variant="destructive" onClick={()=>void apply([current.repository],{enabled:false,paused:false,interval_seconds:current.interval_seconds})}>删除计划</Button>}
            <Button variant="ghost" onClick={()=>{if(sync||start)close();else edit(undefined)}}>取消</Button>
            <Button disabled={!draft.length||draft.some(id=>!snapshot.has(id))||(!sync&&(!title.trim()||!supported(interval)))} onClick={()=>void apply(draft,sync?undefined:{enabled:true,paused:!!current?.paused,interval_seconds:interval})}>{sync?'同步':'保存计划'}</Button>
          </div>
        </fieldset>:<>
          <div className={page?'catalog-top':'plan-actions'}>
            {page&&<h1>同步计划</h1>}
            <div className="catalog-actions">{!!choices.length&&<Button disabled={pending||needsRefresh} onClick={()=>{select(undefined);name('');when(3600);edit([]);report('')}}><Plus/>添加计划</Button>}</div></div>
          {!active.length&&!message&&<small>{choices.length?'暂无同步计划':'添加仓库后即可安排同步'}</small>}
          {active.map(s=><div className="plan-row" key={s.repository}>
            <div className="min-w-0 grow"><strong>{savedTitle(s)}</strong>
              <small>{s.repository} · 每 {duration(s.interval_seconds)} · {s.paused?'已暂停':s.next_sync?'下次 '+nextLabel(Number(s.next_sync)*1000):'等待调度'}</small>
            </div>
            <Switch aria-label={'启用计划 '+s.repository} checked={!s.paused} disabled={pending||needsRefresh} onCheckedChange={enabled=>void apply([s.repository],{enabled:true,paused:!enabled,interval_seconds:s.interval_seconds})}/>
            <Button variant="outline" size="sm" disabled={pending||needsRefresh} onClick={()=>void apply([s.repository])}>立即同步</Button>
            <Button variant="ghost" size="sm" disabled={pending||needsRefresh} onClick={()=>{select(s);name(savedTitle(s));when(s.interval_seconds);edit([s.repository]);report('')}}><Timer/>编辑</Button>
          </div>)}
        </>}
      </>}
  </>
  if(page&&!draft)return <div className="published-catalog triai-plan-sheet grid gap-4">{content}</div>
  return <Dialog open onOpenChange={open=>{if(!open&&!pending){if(page)edit(undefined);else close()}}}>
    <DialogContent aria-describedby={undefined} className="triai-plan-sheet sm:max-w-xl max-h-[88dvh] overflow-y-auto p-6" showCloseButton={!pending}>
      <DialogTitle>{sync?'同步仓库':draft?'定时同步':'同步计划'}</DialogTitle>
      {content}
    </DialogContent>
  </Dialog>
}
