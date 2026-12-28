import {useMemo} from 'react'
import type {Release} from '../../api/contracts'
import {traceTiming,type TraceRow} from '../../api/traceTimeline'
import {EventTimeline,type TimedEvent} from './EventTimeline'
import './calls.css'

// One event can have several observations, each with its own trace honey.
// Keep every distinct event, including simultaneous attempts. The full list
// of object-specific honey links remains in the trace rows above the graph.
function collect(rows:readonly TraceRow[]){
  const events=new Map<string,TimedEvent>()
  const records=new Map<string,string>()
  let scope:string|undefined
  let missing=0
  for(const row of rows){
    if('windows' in row)continue
    const timing=traceTiming(row)
    if(!timing){missing++;continue}
    const {run,generation,deployment,send,write,parents}=timing
    const current=JSON.stringify([run,deployment,generation,send.id])
    scope??=current
    if(scope!==current)return
    for(const event of [send,write]){
      const record=JSON.stringify([event.attempt,event.instance,event.process,event.thread,event.clock,event.start,event.end])
      const previous=records.get(event.id)
      if(previous!==undefined){
        if(previous!==record)return
        continue
      }
      records.set(event.id,record)
      events.set(event.id,{
        ...event,run,name:event===send?'发送':'写入',honey:row.honey_id,
        coverage:{deployment,generation,attempt:event.attempt,groups:[],parents:parents.get(event.id),
          chain:{kind:row.relation==='R81'?'observed':'gap',send:send.id,write:write.id}},
      })
    }
  }
  return {events:[...events.values()],missing}
}

export function RuntimeTimeline({context,rows}:{context:Release;rows:readonly TraceRow[]}){
  const page=useMemo(()=>collect(rows),[rows])
  if(!page)return <p role="status">运行记录不一致，无法合并时间轴。</p>
  if(!page.events.length)return null
  return <>
    {page.missing>0&&<p>另有 {page.missing} 条写入记录缺少时间信息。</p>}
    <EventTimeline key={rows.length} context={{workspace:context.workspace,release:context.release}} events={page.events}/>
  </>
}
