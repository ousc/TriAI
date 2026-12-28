import {useCallback,useLayoutEffect,useRef,useState,useSyncExternalStore} from 'react'
import {ArrowRight,GitCompare} from 'lucide-react'
import type {Management} from '../../api/repositoryManagement'
import AIFileTree from '@/components/kokonutui/ai-file-tree'
import {navigate} from '../../navigation/routes'
import {Notice} from '../../ui/Controls'
import {SyncPanel} from './SyncPanel'
import {BindingEditor} from './BindingEditor'
import {DirectoryBrowser} from './DirectoryBrowser'
import {rememberTracking,restoreTracking} from './trackingPreference'
import type {SyncStatus,TrackedBranch} from './sync'
import './revision-tree.css'

// Keep local inspection separate from changing the service's default tracking.
// A scheduler generation advances on a new job, even for unchanged bindings.
// Remember the binding only. Always take its release from fresh status.
const identity=(b:TrackedBranch)=>JSON.stringify([b.tracking,b.selection,b.profile,b.dependencies])
function RevisionTree({management,data,busy,expand,restoreFocus,current,picked,pick}:{
  management:Management;data:SyncStatus;busy:boolean;expand:(id:string)=>void;restoreFocus:()=>boolean
  current?:string;picked?:string;pick:(value?:string,restoring?:boolean)=>void
}){
  const explicit=data.branches.find(b=>identity(b)===picked)
  useLayoutEffect(()=>{
    if(picked){
      if(!explicit)pick(undefined)
      return
    }
    let live=true
    const current=()=>live&&!management.grant.aborted&&management.workspace===data.workspace&&
      management.repositories.includes(data.repository)
    void restoreTracking(data.workspace,data.repository,data.branches.map(identity),current)
      .then(value=>{if(value&&current())pick(value,true)})
    return ()=>{live=false}
  },[explicit,picked,pick,data,management])
  const matches=current?data.branches.filter(b=>b.release===current):[]
  const branch=explicit
    ??(matches.length===1?matches[0]:matches.find(b=>b.tracking===data.default_tracking))
    ??data.branches.find(b=>b.tracking===data.default_tracking)
  const release=branch?.release
  return <div className="revision-browser">
    <AIFileTree repositories={management.repositories} repository={data.repository}
      selected={branch?.tracking} busy={busy} onExpand={expand} restoreFocus={restoreFocus}
      revisions={data.branches.map(b=>({
        id:b.tracking,primary:b.tracking===data.default_tracking,missing:b.missing,
        ...('branch' in b.selection?{kind:'branch' as const,name:b.selection.branch}:
          {kind:'commit' as const,name:b.selection.commit}),
      }))}
      onSelect={id=>{
        const row=data.branches.find(b=>b.tracking===id)
        if(row&&!management.grant.aborted) pick(identity(row))
      }}/>
    {branch && <div className="revision-detail" role="region" aria-label="所选跟踪目标">
      <strong>{branch.tracking} · {branch.missing?'引用失联':release?'已发布':'尚未发布'}</strong>
      <dl>
        <dt>构建配置</dt><dd>{branch.profile}</dd>
        <dt>依赖快照</dt><dd>{branch.dependencies}</dd>
        {branch.published_commit&&<><dt>发布提交</dt><dd><code>{branch.published_commit}</code></dd></>}
        {release&&<><dt>发布</dt><dd>{release}</dd></>}
      </dl>
      {release&&<div className="aux-line">
        <button type="button" disabled={busy} onClick={()=>{
          if(!busy&&!management.grant.aborted) navigate({page:'overview',context:{workspace:data.workspace,release}})
        }}>{branch.missing?'查看历史发布':'查看此发布'}<ArrowRight aria-hidden size={16}/></button>
        {current===release&&<span>当前发布</span>}
        {current&&current!==release&&management.repositories.length===1&&
          <button type="button" disabled={busy} onClick={()=>{
            if(!busy&&!management.grant.aborted)
              navigate({page:'repositories',context:{workspace:data.workspace,release}})
          }}><GitCompare aria-hidden size={16}/>切换至此发布</button>}
      </div>}
    </div>}
  </div>
}

export function ManagedRepositories({management,workspace,release}:{management?:Management;workspace:string;release?:string}){
  const [binding,bind]=useState({management,epoch:0})
  const revoked=useSyncExternalStore(listener=>{
    management?.grant.addEventListener('abort',listener)
    return ()=>management?.grant.removeEventListener('abort',listener)
  },()=>!!management?.grant.aborted)
  if(binding.management!==management){
    bind({management,epoch:binding.epoch+1})
    return null
  }
  if(!management||management.workspace!==workspace||revoked) return <Notice>
    {revoked?'仓库管理授权已撤销':'此连接未开放仓库管理'}
  </Notice>
  return <AuthorizedRepositories key={JSON.stringify([binding.epoch,workspace,release])}
    workspace={workspace} release={release} management={management}/>
}

function AuthorizedRepositories({management,workspace,release}:{management:Management;workspace:string;release?:string}){
  const [selected,choose]=useState('')
  const [editing,setEditing]=useState(false)
  const [picks,remember]=useState(()=>new Map<string,string>())
  const focus=useRef<string|undefined>(undefined)
  const repository=management.repositories.includes(selected)?selected:management.repositories[0]
  const pick=useCallback((value?:string,restoring=false)=>{
    if(management.grant.aborted||management.workspace!==workspace||!management.repositories.includes(repository))return
    if(!restoring)rememberTracking(workspace,repository,value,management.grant)
    remember(previous=>{
      if(restoring&&previous.has(repository))return previous
      const next=new Map(previous)
      if(value)next.set(repository,value)
      else next.delete(repository)
      return next
    })
  },[management,workspace,repository])
  if(!repository)return <Notice>暂无已授权仓库</Notice>
  return <div className="workspace-content" role="region" aria-label={'当前仓库 · '+repository}>
    <div className="workspace-line">
      <h2>分支与同步</h2>
      <label>管理仓库<select aria-label="管理仓库" className="field" value={repository} onChange={event=>{
        focus.current=undefined
        const id=event.target.value
        if(!management.grant.aborted&&management.repositories.includes(id))choose(id)
      }}>
        {management.repositories.map(id=><option key={id} value={id}>{id}</option>)}
      </select></label>
    </div>
    {management.bindings && (editing
      ? <BindingEditor key={repository} host={management.bindings} workspace={workspace}/>
      : <button onClick={()=>setEditing(true)}>编辑分支与依赖</button>)}
    {release&&management.directory?.workspace===workspace&&management.directory.repository===repository&&
      <DirectoryBrowser key={JSON.stringify([workspace,repository,release])} host={management.directory} release={release}/>}
    <SyncPanel key={JSON.stringify([workspace,repository])} host={management} scope={{workspace,repository}} watch
      navigation={(data,busy)=><RevisionTree management={management} data={data} busy={busy} current={release}
        picked={picks.get(repository)} pick={pick}
        expand={id=>{
          if(!management.grant.aborted&&management.repositories.includes(id)){
            focus.current=id
            choose(id)
          }
        }}
        restoreFocus={()=>{
          if(focus.current!==repository) return false
          focus.current=undefined
          return document.activeElement===document.body
        }}/>}
    />
  </div>
}
