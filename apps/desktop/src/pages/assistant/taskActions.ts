import {ServiceError} from '../../api/contracts'
import type {Session} from '../pulls/client'
import {advance,allowed,identity,phases,readJobs,type Job} from '../tasks/jobs'

export const taskActions:Record<string,string>={
  'task.list':'列出索引任务',
  'task.status':'查看索引任务状态',
  'task.retry':'重试索引任务',
  'task.cancel':'取消索引任务',
}

function describe(job:Job,latest:boolean){
  const {id,phase,revision,sequence,reset}=job
  const operation=latest?allowed(phase):undefined
  return {job_id:id,phase,label:phases[phase],revision,sequence,reset,latest,
    available_action:operation?'task.'+operation:null}
}

// A write targets the confirmed job handle, never the newest job by implication.
// The desktop approval dialog runs before this handler.
export async function runTask(action:string,args:Record<string,unknown>,session:Session|undefined,signal:AbortSignal){
  const invalid={error:'BAD_FRAME'}
  signal.throwIfAborted()
  if(!Object.hasOwn(taskActions,action)||!args||typeof args!=='object'||Array.isArray(args))return invalid
  const list=action==='task.list'
  const keys=list?['repository','limit']:['repository','job_id']
  if(Object.keys(args).some(key=>!keys.includes(key))||!Object.hasOwn(args,'repository'))return invalid
  const {repository,job_id,limit=12}=args
  if(typeof repository!=='string'||!repository||typeof limit!=='number'||!Number.isInteger(limit)||limit<1||limit>50)return invalid
  const host=session?.management
  if(!session||session.remote||!host?.task||host.workspace!==session.workspace)return {error:'UNAVAILABLE'}
  const {workspace,task}=host
  const scope={workspace,repository}
  const check=()=>{
    signal.throwIfAborted()
    if(session.grant.aborted||host.grant.aborted||!host.repositories.includes(repository))throw new ServiceError('FORBIDDEN')
    if(session.status()!=='connected')throw new ServiceError('UNAVAILABLE')
  }
  let sent=false
  try{
    check()
    if(list){
      const {jobs,total}=await readJobs(task,scope,signal,[],limit)
      check()
      return {repository,items:jobs.map((job,i)=>describe(job,i===0)),total,truncated:jobs.length<total}
    }
    if(!Object.hasOwn(args,'job_id')||typeof job_id!=='string')return invalid
    const before=identity(job_id)
    const request={...scope,job_id}
    if(action==='task.status'){
      const {job_ids}=await task('jobs',scope,signal)
      check()
      if(!job_ids.includes(job_id))return {error:'UNKNOWN_JOB'}
      const ids=job_ids.map(identity)
      if(new Set(job_ids).size!==ids.length||ids.some(id=>id.epoch!==before.epoch))return invalid
      const page=await task('job_events',{...request,after:'0'},signal)
      check()
      return {repository,...describe(advance(job_id,undefined,page),ids.every(id=>id.serial<=before.serial))}
    }
    const {jobs}=await readJobs(task,scope,signal,[],1)
    check()
    const current=jobs[0]
    if(!current||current.id!==job_id)return {error:'STALE_PARENT'}
    const operation=allowed(current.phase)
    if(!operation||action!=='task.'+operation)return {error:'ACTION_UNAVAILABLE',phase:current.phase}
    sent=true
    if(operation==='cancel'){
      const {cancelled}=await task('job_cancel',request,signal)
      check()
      if(cancelled)window.dispatchEvent(new Event('triai:index-activity'))
      return {repository,job_id,cancelled}
    }
    const reply=await task('job_retry',request,signal)
    check()
    const next=identity(reply.job_id)
    if(next.epoch!==before.epoch||next.serial<=before.serial)throw new ServiceError('BAD_FRAME')
    window.dispatchEvent(new Event('triai:index-activity'))
    return {repository,previous_job_id:job_id,job_id:reply.job_id,accepted:true}
  }catch(error){
    signal.throwIfAborted()
    const code=error instanceof ServiceError?error.code:'UNAVAILABLE'
    return sent?{error:code,do_not_retry:true}: {error:code}
  }
}
