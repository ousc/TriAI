import {useEffect,useState} from 'react'
import type {Management} from '../../api/repositoryManagement'
import {publishedSelection,type SavedSetup,type SetupPicker} from '../../api/setup'
import {setupPort} from '../assistant/repositoryPort'
import type {SetupActivity} from '../repositories/Setup'
import {failureLabels,type SyncStatus} from '../repositories/sync'

export const filters=['all','ready','running','attention'] as const
export type Filter=typeof filters[number]
export type Counts=Record<Filter,number>
export const labels=['全部','已同步','更新中','需处理']
export type Row={id:string;name:string;branch:string;rev:string;s:number;reason?:string;selection?:boolean}
type Options={
  management?:Management;picker?:SetupPicker;setup?:SetupActivity;release?:string
  repositories?:readonly string[];desktopStore?:boolean
}

function project(id:string,record?:SyncStatus|null):Row{
  const branches=record?.branches??[]
  const branch=branches.find(b=>b.tracking===record?.default_tracking)??branches[0]
  const failure=record?.failure??branches.find(b=>b.failure)?.failure
  const updating=record?.running||record?.manual_pending
  const missing=branches.some(b=>b.missing)
  const changed=branches.some(b=>b.remote_commit&&b.remote_commit!==b.published_commit)
  const rev=branch?.published_commit??branches.find(b=>b.published_commit)?.published_commit??''
  const reason=record===undefined?'读取中':record===null?'读取失败':updating?undefined:
    failure?failureLabels[failure]:missing?'引用失联':changed?'待同步':!rev?'尚未发布':undefined
  return {id,name:id,branch:branch?('branch' in branch.selection?branch.selection.branch:branch.selection.commit.slice(0,7)):'',rev,
    s:record===undefined?3:updating?1:reason?2:0,reason}
}

function fromSelection(saved:SavedSetup,setup?:SetupActivity,published=false):Row[]{
  return saved.repositories.map(({name,branch,commit})=>({
    id:name,name,branch,selection:true,rev:published?commit:'',s:setup?.error?2:setup?.running?1:published?0:2,
    reason:setup?.error?setup.text:setup?.running?setup.text:published?undefined:'尚未发布',
  }))
}

export function useCatalog({picker,setup,release,management,repositories,desktopStore}:Options){
  const [generation,refresh]=useState(0)
  useEffect(()=>{
    const wake=()=>refresh(n=>n+1)
    window.addEventListener('triai:index-activity',wake)
    return ()=>window.removeEventListener('triai:index-activity',wake)
  },[])
  const [state,set]=useState<{owner?:Management|SetupPicker;release?:string;rows:Row[];failed?:boolean}>()
  useEffect(()=>{
    const owner=management??picker
    const controller=new AbortController()
    const signal=controller.signal
    function publish(rows:Row[],failed=false){
      if(!signal.aborted)set({owner,release,rows,failed})
    }
    function revoke(){publish([],true);controller.abort()}
    let timer:ReturnType<typeof setTimeout>|undefined
    function manage(port:Management){
      if(signal.aborted)return
      if(port.grant.aborted){revoke();return}
      port.grant.addEventListener('abort',revoke,{once:true})
      const rows=port.repositories.map(id=>project(id))
      publish(rows.slice())
      // Limit IPC fan-out. Keep idle repository statuses until a publication
      // changes; refresh only the repositories that report ongoing work.
      async function read(indices:number[]){
        let cursor=0
        async function worker(){
          while(!signal.aborted&&cursor<indices.length){
            const i=indices[cursor++],repository=port.repositories[i]
            try {
              const status=await port.request({workspace:port.workspace,repository,action:'status'},signal)
              rows[i]=project(repository,status)
            }catch{rows[i]=project(repository,null)}
            if(i===0||i%32===31)publish(rows.slice())
          }
        }
        await Promise.all(Array.from({length:Math.min(4,indices.length)},worker))
        publish(rows.slice())
        const running=indices.filter(i=>rows[i].s===1)
        if(!signal.aborted&&running.length)timer=setTimeout(()=>void read(running),3000)
      }
      void read(rows.map((_,i)=>i))
    }
    if(picker){
      const saved=setupPort(picker)?.snapshot().saved
      publish(saved?fromSelection(saved,setup,!!picker.publishedOnly||!!setup?.done):[],setup?.error)
    }else if(desktopStore&&release){
      void publishedSelection().then(saved=>{
        if(!saved.repositories.length&&management)manage(management)
        else publish(fromSelection(saved,undefined,true))
      },()=>management?manage(management):publish([],true))
    }else if(management)manage(management)
    else publish((repositories??[]).map(id=>({...project(id),s:2,reason:'版本未知'})))
    return ()=>{controller.abort();clearTimeout(timer);management?.grant.removeEventListener('abort',revoke)}
  },[picker,setup,management,desktopStore,release,repositories,generation])
  if(!state||state.owner!==(management??picker)||state.release!==release)return
  return state
}
