// Explicit browser demo only. The hosted desktop requests these projections.
import { ServiceError } from '../api/contracts'
import { forVersion,matrix,versions,type Row } from '../sample'
import type { CallEdge, CallHost } from './calls/CallHierarchy'
import type { TimedEvent } from './calls/EventTimeline'
import type { CompareHost, Difference } from './compare/ComparePage'
import type { ImpactHost, ImpactReason } from './impact/ImpactPage'

function source(workspace:string,release:string) {
  const version = versions.find(v=>v.commit===release)
  if (!version || workspace !== 'fixture') throw new ServiceError('NO_RELEASE')
  return version
}
const symbol = (index:number)=>String(index+256)
const honey = (index:number)=>String(index+1000)
const repo = (row:Row)=>row.file.startsWith('bus/')?'event-bus':'messenger'
function timeline(data:Row[],release:string):TimedEvent[] {
  return data.map((row,i)=>({
    run:release+'-A', clock:'demo',process:row.depth<3?'sender':'receiver',thread:'main',
    id:symbol(i),name:row.event,start:String(Math.round(row.time*1e6)),end:String(Math.round((row.time+row.duration)*1e6)),
    honey:honey(i),coverage:{state:'1',deployment:'local',generation:'1',attempt:'1',groups:[],chain:{kind:'unknown'}},
  }))
}
export function sampleAnalysis() {
  const calls:CallHost = {
    roots({workspace,release}) {
      const v = versions.find(item=>item.commit === release)
      if (!v || workspace!=='fixture') return []
      return forVersion(v).map((row,i)=>({name:row.name,symbol:symbol(i),target:'1'}))
    },
    async read({workspace,release,symbol:from,direction}) {
      const version = source(workspace,release)
      const data = forVersion(version)
      const parent:number[] = []
      const items:CallEdge[] = []
      data.forEach((row,index)=>{
        parent[row.depth] = index
        if (!row.depth) return
        const caller = parent[row.depth-1]
        const incoming = direction === 'incoming'
        if (symbol(incoming?index:caller)!==from) return
        const i = incoming?caller:index
        const selected = data[i]
        const repository = repo(selected)
        items.push({caller:symbol(caller),callee:symbol(index),site:data[caller].file+':'+data[caller].line,
          honey_id:honey(i),hop:{name:selected.name,location:selected.file+':'+selected.line,repository,
            commit:repository==='messenger'?version.commit:version.bus,target:'1',implementations:[],
            protocol:row.kind==='IPC'?{source:'write',destination:'receive',condition:'通道 EVENT'}:undefined,
            events:timeline(data,release)}})
      })
      return {workspace,release,coverage:'partial',items,next_cursor:null}
    },
  }
  const impact:ImpactHost = {
    changes({release}) {return release===versions[0].commit?['EVENT']:[]},
    async read({workspace,release,change}) {
      const data = forVersion(source(workspace,release))
      const items:ImpactReason[] = change==='EVENT' ? data.flatMap((row,i) =>
        row.name==='receive' || row.name==='on_event' ? [{
          old_use:symbol(i),honey_id:honey(i),repository:repo(row),module:'EVENT',
          location:row.file+':'+row.line,kind:row.name==='receive'?'direct' as const:'potential' as const,
          reason:row.name==='receive'?'新增分发步骤':'回调入口已调整',
        }] : []) : []
      return {workspace,release,coverage:'partial',items,next_cursor:null}
    },
  }
  const compare:CompareHost = {
    releases:()=>versions.map(version=>version.commit),
    async read({workspace,release,other_release}) {
      const a = source(workspace,release)
      const b = source(workspace,other_release)
      const differences = matrix.map(([name,old,now]):Difference=>{
        const cell = (v:typeof a)=>{
          const value = v.branch==='main'?now:old
          const index = forVersion(v).findIndex(row=>row.name===name)
          return value && index>=0?{value,honey:honey(index)}:null
        }
        const before = cell(a), after = cell(b)
        const row = forVersion(versions[0]).find(item=>item.name===name)!
        return {id:name,repository:repo(row),symbol:name,relation:'调用目标',before,after,
          status:!before?'added':!after?'withdrawn':before.value===after.value?'same':'changed',
          continuity:[]}
      })
      return {workspace,release,other_release,differences,next_cursor:null,coverage:'partial'}
    },
  }
  return {calls,impact,compare}
}
