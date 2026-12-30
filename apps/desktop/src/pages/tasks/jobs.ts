import {ServiceError} from '../../api/contracts'
import type {LocalOutput} from '../../api/local.generated'
import type {JobPort} from '../../api/repositoryManagement'
import type {SyncScope} from '../repositories/sync'

export const phases={
  queued:'排队中',capturing:'读取提交',analyzing:'分析中',merging:'合并中',
  committing:'保存中',indexing:'更新索引',completed:'已完成',failed:'失败',cancelled:'已取消',
}
export type Phase=keyof typeof phases
export type Job={history?:Phase[];id:string;phase:Phase;sequence:string;revision:string;reset:boolean}
export type JobAction='cancel'|'retry'
const order=Object.keys(phases)
const natural=(text:unknown):text is string=>typeof text==='string'&&/^(0|[1-9][0-9]{0,19})$/.test(text)&&BigInt(text)<=18446744073709551615n
const fail=():never=>{throw new ServiceError('BAD_FRAME')}
export function identity(id:string) {
  const parts=/^(j[a-f0-9]{64})-([0-9]+)-([1-9][0-9]*)$/.exec(id)
  if(!parts||!natural(parts[2])||!natural(parts[3]))return fail()
  return {epoch:parts[1]+'-'+parts[2],serial:BigInt(parts[3])}
}
export const terminal=(phase:Phase)=>phase==='completed'||phase==='failed'||phase==='cancelled'
export function allowed(phase:Phase):JobAction|undefined {
  if(phase==='failed'||phase==='cancelled')return 'retry'
  if(['queued','capturing','analyzing','merging'].includes(phase))return 'cancel'
}

// Job cursors belong to a single handle. They are never compared across jobs
// or treated as the sequence of an entire workspace.
export function advance(id:string,prior:Job|undefined,page:LocalOutput['job_events']):Job {
  if(!natural(page.sequence)||page.sequence==='0'||prior&&prior.id!==id)return fail()
  if(page.gap&&page.events.length!==1)return fail()
  let current=prior
  for(const encoded of page.events){
    let event
    try{event=JSON.parse(encoded)}catch{return fail()}
    if(!event||typeof event!=='object'||Array.isArray(event)||Object.keys(event).length!==4||
      !natural(event.sequence)||event.sequence==='0'||event.reset!==page.gap||
      typeof event.phase!=='string'||!Object.hasOwn(phases,event.phase)||
      typeof event.revision!=='string'||!event.revision.trim()||/\p{Cc}/u.test(event.revision))return fail()
    const seq=BigInt(event.sequence)
    const last=BigInt(current?.sequence??'0')
    if(seq<=last||(!page.gap&&seq!==last+1n))return fail()
    if(current&&(current.revision!==event.revision||terminal(current.phase)||
      order.indexOf(event.phase)<=order.indexOf(current.phase)))return fail()
    if(!current&&!page.gap&&event.phase!=='queued')return fail()
    current={id,history:[...(current?.history??[]),event.phase],phase:event.phase,sequence:event.sequence,revision:event.revision,reset:event.reset}
  }
  if(!current||current.sequence!==page.sequence)return fail()
  return current
}

export async function readJobs(port:JobPort,scope:SyncScope,signal:AbortSignal,
  prior:readonly Job[],limit:number,recovering=false) {
  const {job_ids}=await port('jobs',scope,signal)
  signal.throwIfAborted()
  if(new Set(job_ids).size!==job_ids.length)return fail()
  const ids=job_ids.map(id=>({id,...identity(id)}))
  if(ids.some(x=>x.epoch!==ids[0].epoch))return fail()
  ids.sort((a,b)=>a.serial>b.serial?-1:a.serial<b.serial?1:0)
  if(prior.length&&ids.length){
    const latest=identity(prior[0].id)
    if(latest.epoch===ids[0].epoch&&latest.serial>ids[0].serial)return fail()
  }
  const known=new Map(prior.map(job=>[job.id,job]))
  const jobs:Job[]=[]
  // Keep the management port serial and page historical tasks on demand.
  for(const {id} of ids.slice(0,limit)){
    const previous=known.get(id)
    if(!recovering&&previous&&terminal(previous.phase)){jobs.push(previous);continue}
    const fetch=async(after:string)=>{
      signal.throwIfAborted()
      const page=await port('job_events',{...scope,job_id:id,after},signal)
      signal.throwIfAborted()
      return page
    }
    const page=await fetch(previous?.sequence??'0')
    if(page.gap&&previous){
      // Re-read the individual handle, accepting a retained reset checkpoint
      // only when its revision and watermark agree with the observed gap.
      const checkpoint=advance(id,previous,page)
      const fresh=advance(id,undefined,await fetch('0'))
      if(fresh.revision!==checkpoint.revision||BigInt(fresh.sequence)<BigInt(checkpoint.sequence)||
        (fresh.sequence===checkpoint.sequence?fresh.phase!==checkpoint.phase:
          terminal(checkpoint.phase)||order.indexOf(fresh.phase)<=order.indexOf(checkpoint.phase)))return fail()
      jobs.push(fresh)
    }else jobs.push(advance(id,previous,page))
  }
  return {jobs,total:ids.length}
}
