import {workspaceBrowser} from '@/api/workspaceBrowser'
import {crossEvidence} from './crossEvidence'
import type {SourceLink} from './selectionTools'

export function workspaceEvidence(ctx:SourceLink,provider:string):SourceLink {
  if(!workspaceBrowser||'__TAURI_INTERNALS__' in window)return ctx
  const ids=JSON.parse(ctx.scope)
  const repo=ctx.repo??(ids.length===2?ids[0]:undefined)
  if(!repo)return ctx
  const {start,end}=ctx.selection
  return {...ctx,
    cross:crossEvidence(ctx.scope,{repo,commit:ids.at(-1),path:ctx.file.name,start,end},provider),
    search:async(query,signal,target)=>{
      const response=await fetch('/__triai/evidence',{method:'POST',signal,redirect:'error',
        headers:{'Content-Type':'application/json','x-triai-dev':'1'},
        body:JSON.stringify({op:'search',query,repo:target})})
      const data=await response.json()
      if(!response.ok||data.error)throw Error('UNAVAILABLE')
      return data.result
    }}
}
