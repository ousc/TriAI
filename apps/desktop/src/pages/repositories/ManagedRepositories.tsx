import {useContext} from 'react'
import {CatalogContext} from './PublishedCatalog'
import {WorkspaceRepositories} from './WorkspaceRepositories'
import {PublishedExport} from './RepositoryManifest'
import {SourceButton} from '../documents/Source'
import {Button as UiButton} from '../../components/ui/Button'
import { Select } from '@/components/ui/Select'
import { Input } from '@/components/ui/Fields'
import {composing} from '../../navigation/keyboard'
import {useCallback,useLayoutEffect,useRef,useState,useSyncExternalStore} from 'react'
import {ArrowRight,FolderGit2,GitCompare,Search,Plus} from 'lucide-react'
import type {Management} from '../../api/repositoryManagement'
import AIFileTree from '@/components/kokonutui/ai-file-tree'
import {navigate} from '../../navigation/routes'
import {Notice} from '../../ui/Controls'
import {SyncPanel} from './SyncPanel'
import {BindingEditor} from './BindingEditor'
import {DirectoryBrowser} from './DirectoryBrowser'
import {rememberTracking,restoreTracking} from './trackingPreference'
import type {SyncStatus,TrackedBranch} from './sync'
import {RepositoryModes,type RepositoryView} from './RepositoryList'
import EmptyState from '@/components/kokonutui/empty-state'
import {RepositoryPages,pageSize,pageStart} from './RepositoryPages'
import './revision-tree.css'
import './managed-catalog.css'

// Keep local inspection separate from changing the service's default tracking.
// A scheduler generation advances on a new job, even for unchanged bindings.
// Remember the binding only. Always take its release from fresh status.
const identity=(b:TrackedBranch)=>JSON.stringify([b.tracking,b.selection,b.profile,b.dependencies])
function RevisionTree({view,management,visible,data,busy,expand,restoreFocus,current,picked,pick}:{
  view:RepositoryView;management:Management;visible:readonly string[];data:SyncStatus;busy:boolean;expand:(id:string)=>void;restoreFocus:()=>boolean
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
    ??data.branches[0]
  const release=branch?.release
  // The published snapshot and the latest fetched tip may differ.
  const published=branch?.published_commit
  const fetched=branch&&('commit' in branch.selection?branch.selection.commit:branch.remote_commit)
  const source=(commit:string,label:string)=>(
    <span role="group" aria-label={label}><SourceButton key={JSON.stringify([data.workspace,data.repository,branch?.tracking,commit])}
      name={data.repository} commit={commit} repository={data.repository} workspace={data.workspace}
      branch={branch&&'branch' in branch.selection?branch.selection.branch:undefined}/></span>
  )
  return <div className="revision-browser managed-catalog">
    {view==='cards'&&<div className="repository-cards"><AIFileTree repositories={visible} repository={data.repository}
      selected={branch?.tracking} busy={busy} onExpand={expand} restoreFocus={restoreFocus}
      revisions={data.branches.map(b=>({
        id:b.tracking,primary:b.tracking===data.default_tracking,missing:b.missing,
        ...('branch' in b.selection?{kind:'branch' as const,name:b.selection.branch}:
          {kind:'commit' as const,name:b.selection.commit}),
      }))}
      onSelect={id=>{
        const row=data.branches.find(b=>b.tracking===id)
        if(row&&!management.grant.aborted) pick(identity(row))
      }}/></div>}
    {view==='table'&&<div className="repository-table">
      <table aria-label="仓库与版本"><thead><tr><th>仓库</th><th>跟踪目标</th><th>当前可查询</th></tr></thead>
        <tbody>{visible.map(id=>{
          const selected=id===data.repository
          if(!selected||!data.branches.length)return <tr key={id} data-selected={selected}>
            <td><UiButton disabled={selected} aria-pressed={selected} onClick={()=>expand(id)}><FolderGit2 aria-hidden/>{id}</UiButton></td>
            <td colSpan={2}>{selected?'暂无跟踪目标':'—'}</td>
          </tr>
          return data.branches.map((item,i)=><tr key={JSON.stringify([id,item.tracking])} data-selected={branch===item}>
            {i===0&&<td rowSpan={data.branches.length}><FolderGit2 aria-hidden/> <bdi>{id}</bdi></td>}
            <td><UiButton aria-pressed={item===branch} onClick={()=>pick(identity(item))}>
              {'branch' in item.selection?item.selection.branch:item.selection.commit.slice(0,12)} · {item.tracking}
            </UiButton></td>
            <td><code title={item.published_commit??undefined}>{item.published_commit?.slice(0,12)??'尚未发布'}</code></td>
          </tr>)
        })}</tbody>
      </table>
    </div>}
    {branch && <div className="revision-detail" role="region" aria-label="所选跟踪目标">
      <strong>{branch.tracking} · {branch.missing?'引用失联':release?'已发布':'尚未发布'}</strong>
      <dl>
        <dt>当前可查询</dt><dd>{published?<><code>{published}</code>{source(published,'已发布源码')}</>:'尚未发布'}</dd>
        <dt>{'commit' in branch.selection?'固定提交':'远端提交'}</dt>
        <dd>{fetched?<><code>{fetched}</code>{fetched!==published&&source(fetched,'跟踪目标源码')}</>:'未获取'}</dd>
        {release&&<><dt>知识库版本</dt><dd>{release}</dd></>}
        <dt>构建配置</dt><dd>{branch.profile}</dd>
        <dt>依赖版本</dt><dd>{branch.dependencies}</dd>
      </dl>
      {release&&<div className="aux-line">
        <UiButton type="button" disabled={busy} onClick={()=>{
          if(!busy&&!management.grant.aborted) navigate({page:'overview',context:{workspace:data.workspace,release}})
        }}>{branch.missing?'查看历史发布':'查看此发布'}<ArrowRight aria-hidden size={16}/></UiButton>
        {current===release&&<span>当前发布</span>}
        {current&&current!==release&&management.repositories.length===1&&
          <UiButton type="button" disabled={busy} onClick={()=>{
            if(!busy&&!management.grant.aborted)
              navigate({page:'repositories',context:{workspace:data.workspace,release}})
          }}><GitCompare aria-hidden size={16}/>切换至此发布</UiButton>}
      </div>}
    </div>}
  </div>
}

type Props={onAdd?:()=>void;management?:Management;workspace:string;release?:string;selection?:string}

export function ManagedRepositories({onAdd,management,workspace,release,selection}:Props){
  const catalog=useContext(CatalogContext)
  const [binding,bind]=useState({management,epoch:0})
  const revoked=useSyncExternalStore(listener=>{
    management?.grant.addEventListener('abort',listener)
    return ()=>management?.grant.removeEventListener('abort',listener)
  },()=>!!management?.grant.aborted)
  if(binding.management!==management){
    bind({management,epoch:binding.epoch+1})
    return null
  }
  if(revoked||management&&management.workspace!==workspace)return <Notice>仓库管理授权已撤销</Notice>
  if(catalog){
    const initial=selection&&management?.repositories.includes(selection)?selection:undefined
    return <WorkspaceRepositories key={JSON.stringify([binding.epoch,workspace,release,initial])}
      management={management} release={release} onAdd={onAdd} selection={initial}
      detail={id=>management&&<AuthorizedRepositories workspace={workspace} release={release}
        management={management} selection={id}/>}/>
  }
  if(!management)return <>{onAdd&&<PublishedExport/>}<EmptyState title={onAdd?"仓库":"未授权仓库管理"} description="" onAdd={onAdd}/></>
  // A link may identify a published fact rather than a managed repository.
  // Match only the original identifier in this grant, before any status read.
  const initial=selection&&management.repositories.includes(selection)?selection:undefined
  return <AuthorizedRepositories key={JSON.stringify([binding.epoch,workspace,release,initial])}
    workspace={workspace} release={release} management={management} selection={initial} onAdd={onAdd}/>
}

function AuthorizedRepositories({onAdd,management,workspace,release,selection}:Props & {management:Management}){
  const [view,setView]=useState<RepositoryView>('cards')
  const [selected,choose]=useState(selection)
  const [query,setQuery]=useState('')
  const [offset,show]=useState(()=>pageStart(selection?management.repositories.indexOf(selection):0))
  const [editor,setEditor]=useState<'closed'|'open'|'collapsed'>('closed')
  const [picks,remember]=useState(()=>new Map<string,string>())
  const focus=useRef<string|undefined>(undefined)
  const repository=selected&&management.repositories.includes(selected)?selected:management.repositories[0]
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
  if(!repository)return <EmptyState title="暂无已授权仓库" description="仓库与分支" onAdd={onAdd}/>
  const needle=query.trim().normalize().toLowerCase()
  const matches=needle?management.repositories.filter(id=>id.normalize().toLowerCase().includes(needle)):management.repositories
  // Keep the active branch and the tree's keyboard focus target while filtering.
  const start=Math.min(offset,pageStart(matches.length-1))
  const page=matches.slice(start,start+pageSize)
  const pinned=!page.includes(repository)
  const visible=pinned?[repository,...page]:page
  function filter(value:string){
    setQuery(value)
    show(value.trim()?0:pageStart(management.repositories.indexOf(repository)))
  }
  function select(id:string,fromTree=false){
    if(management.grant.aborted||management.workspace!==workspace||!management.repositories.includes(id))return
    focus.current=fromTree?id:undefined
    if(id!==repository)setEditor('closed')
    setQuery('')
    show(pageStart(management.repositories.indexOf(id)))
    choose(id)
  }
  return <div className="workspace-content" role="region" aria-label={'当前仓库 · '+repository}>
    <div className="workspace-line">
      <h2><FolderGit2 aria-hidden/>{management.repositories.length===1?<bdi>{repository}</bdi>:'分支与同步'}</h2>
      <RepositoryModes view={view} setView={setView}/>
      {onAdd&&<PublishedExport/>}
      {onAdd&&<UiButton onClick={onAdd}><Plus aria-hidden/>添加仓库</UiButton>}
      {management.repositories.length>1&&<div className="aux-line">
        <label><Search aria-hidden/>
          <Input className="field" aria-label="搜索仓库" placeholder="搜索仓库" value={query}
            onChange={event=>filter(event.target.value)} onKeyDown={event=>{
              if(composing(event.nativeEvent))return
              if(event.key==='Escape'&&query){
                event.preventDefault()
                filter('')
              }else if(event.key==='Enter'&&needle){
                event.preventDefault()
                const id=matches.length===1?matches[0]:matches.find(value=>value===query.trim())
                if(id)select(id)
              }
            }}/>
        </label>
        {needle&&!matches.length?<span role="status">没有匹配的仓库</span>:
          <Select aria-label="管理仓库" value={repository} onValueChange={select}>
            {visible.map(id=><Select.Option key={id} value={id}>{id}</Select.Option>)}
          </Select>}
      </div>}
    </div>
    {matches.length>pageSize&&<div className="catalog-pagination">
      {pinned&&<small>当前仓库 · <bdi>{repository}</bdi></small>}
      <RepositoryPages start={start} total={matches.length} show={show}/>
    </div>}
    {management.bindings && <>
      <UiButton type="button" aria-expanded={editor==='open'}
        onClick={()=>setEditor(value=>value==='open'?'collapsed':'open')}>
        {editor==='open'?'收起分支与依赖':'编辑分支与依赖'}
      </UiButton>
      {editor!=='closed'&&<div hidden={editor==='collapsed'}>
        <BindingEditor key={repository} host={management.bindings} workspace={workspace}/>
      </div>}
    </>}
    {release&&management.directory?.workspace===workspace&&management.directory.repository===repository&&
      <DirectoryBrowser key={JSON.stringify([workspace,repository,release])} host={management.directory} release={release}/>}
    <SyncPanel key={JSON.stringify([workspace,repository])} host={management} scope={{workspace,repository}} watch
      navigation={(data,busy)=><RevisionTree view={view} management={management} visible={visible} data={data} busy={busy} current={release}
        picked={picks.get(repository)} pick={pick}
        expand={id=>select(id,true)}
        restoreFocus={()=>{
          if(focus.current!==repository) return false
          focus.current=undefined
          return document.activeElement===document.body
        }}/>}
    />
  </div>
}
