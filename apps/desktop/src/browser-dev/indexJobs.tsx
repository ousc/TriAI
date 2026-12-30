import {useEffect,useState,useRef,useMemo} from 'react'
import {TaskDetails,type TaskDetail} from '../pages/tasks/TaskDetails'
import {Button} from '@/preview/ui/button'
import {buildProblem} from '../api/setup'
import type {ManifestItem} from '../pages/repositories/RepositoryManifest'

import {repositoryKey} from './local'

export function indexFailure(error:string){
 switch(error){
  case 'NO_ORIGIN': return '仓库没有配置远程地址'
  case 'FETCH_FAILED': return '拉取失败，请检查网络和仓库权限'
  case 'NO_SOURCES': return '该提交没有可收录的文本文件'
  case 'FORBIDDEN': return '仓库副本已失效'
  case 'BAD_BRANCH': return '找不到跟踪分支'
  case 'STALE': return '分支已更新，请同步仓库'
  case 'LIMIT': return '文件超出索引大小限制'
  case 'PARTIAL': return '部分内容未能解析'
  case 'BINARY': return '二进制文件无法建立文本索引'
  default: return buildProblem(error)
 }
}

type Item={name:string;branch:string;url?:string;includeDirs?:string[]}
type Job=Item&{id:string;sync?:boolean;steps?:string[];cancellable?:boolean;targetCommit?:string;commit:string;step:string;status:'running'|'done'|'failed'|'cancelled';files?:number;sharedSnapshot?:boolean;approvedFiles?:number;navigationFiles?:number;error?:string}
export function useIndexJobs(rows:ManifestItem[]){
 const [all,set]=useState<Job[]>([])
 const [error,warn]=useState('')
 const [focus,select]=useState('')
 const [pending,wait]=useState('')
 const [actionError,report]=useState('')
 const serial=useRef(0)
 async function read(add?:Item[],strict=false,command?:{action:string;id:string}){
  const ticket=++serial.current
  try{
   const r=await fetch('/__triai/index',{method:'POST',headers:{'Content-Type':'application/json','x-triai-dev':'1'},body:JSON.stringify(command??{add})})
   const data=await r.json()
   if(r.ok===false||!Array.isArray(data.result))throw Error(data.error??'UNAVAILABLE')
   if(serial.current===ticket){set(data.result);warn('')}
  }catch(e){
   if(!command&&serial.current===ticket)warn('未能读取索引进度')
   if(strict)throw e
  }
 }
 useEffect(()=>{
  const wake=()=>void read()
  wake()
  window.addEventListener('triai:index-activity',wake)
  return ()=>{serial.current++;window.removeEventListener('triai:index-activity',wake)}
 },[])
 const tracked=useMemo(()=>{
  const unique=new Map<string,Set<string>|null>()
  for(const row of rows){
   const id=repositoryKey(row)
   unique.set(id,unique.has(id)?null:new Set(row.branches))
  }
  return unique
 },[rows])
 const visible=all.filter(job=>tracked.get(repositoryKey(job))?.has(job.branch))
 const jobs=visible.filter(j=>!j.sync)
 const grouped=new Map<string,Job[]>()
 for(const job of jobs){
  const id=repositoryKey(job)
  const matches=grouped.get(id)??[]
  matches.push(job)
  grouped.set(id,matches)
 }
 const cancelled=visible.filter(j=>j.status==='cancelled')
 const running=visible.filter(j=>j.status==='running')
 const failed=visible.filter(j=>j.status==='failed')
 const current=running[0]??failed.find(j=>j.error!=='NO_SOURCES')??failed[0]??cancelled[0]
 useEffect(()=>{
  if(pending||error||!rows.length)return
  const timer=setTimeout(()=>void read(),running.length?900:15000)
  return ()=>clearTimeout(timer)
 },[all,error,running.length,rows.length,pending])
 function changeScope(row:ManifestItem,includeDirs:string[]){
  return read(row.branches.map(branch=>({name:row.name,branch,url:row.url??undefined,includeDirs})),true)
 }
 function start(name:string,branch:string,url?:string){void read([{name,branch,url}])}
 function state(row:ManifestItem){
  const matches=grouped.get(repositoryKey(row))??[]
  if(matches.some(j=>j.status==='running'))return 1
  return matches.length===row.branches.length&&matches.every(j=>j.status==='done')?0:2
 }
 const counts=[0,0,0,rows.length]
 for(const row of rows)counts[state(row)]++
 async function act(job:Job,action:'cancel'|'retry'){
  if(pending)return
  wait(job.id);report('')
  try{
   await read(undefined,true,{id:job.id,action})
   if(action==='retry')select('')
  }catch{
   report(action==='retry'?'重试未确认，请检查最新状态':'取消未确认，请检查最新状态')
   await read()
  }finally{wait('')}
 }
 const details:TaskDetail[]=[...running,...failed,...cancelled].map(job=>{
  const action=job.status==='running'?(job.cancellable?'cancel':undefined):'retry'
  const steps=job.steps??[job.step]
  return {
   key:job.id,label:job.name+' · '+job.branch,revision:(job.targetCommit??job.commit??'').slice(0,12),
   phase:job.step.split(' · ')[0],error:job.error?indexFailure(job.error):undefined,
   steps:steps.map((content,i)=>({id:String(i),content,status:i<steps.length-1?'completed':
     job.status==='running'&&content!=='排队中'?'in_progress':'pending'})),
   action,disabled:!!pending,execute:()=>action&&void act(job,action)
  }
 })
 const done=visible.length-details.length
 const activity={
  text:error||(current?current.name+' · '+(current.error?indexFailure(current.error):current.step):''),
  tasks:{active:running.length,failed:failed.length,cancelled:cancelled.length,completed:done,total:visible.length},
  running:!!running.length,error:!!error||!!failed.length,
  detail:<>
   {error&&<Button onClick={()=>void read()}>重新读取</Button>}
   {actionError&&<small role="alert" className="bad">{actionError}</small>}
   <TaskDetails tasks={details} focus={focus} onSelect={select}/>
  </>
 }
 return {jobs,state,activity,counts,read,start,changeScope}
}
