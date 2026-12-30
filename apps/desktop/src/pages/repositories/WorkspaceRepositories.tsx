import {useContext,useEffect,useMemo,useState,type ReactNode} from 'react'
import {ArrowLeft,GitBranch} from 'lucide-react'
import {Button} from '@/preview/ui/button'
import EmptyState from '@/components/kokonutui/empty-state'
import {publishedSelection,type SavedSetup} from '@/api/setup'
import type {Management} from '@/api/repositoryManagement'
import {removePublished,restoreManifest} from './RepositoryManifest'
import {CatalogContext,PublishedCatalog,RepositoryCatalog,ScheduleUnavailable,type CatalogRow} from './PublishedCatalog'
import {useCatalog} from '../overview/useCatalog'

type Props={
  release?:string
  management?:Management
  onAdd?:()=>void
  selection?:string
  detail:(selection:string)=>ReactNode
}

// The sync grant and the published selection have independent identities.
// Never derive a control-port repository ID from a name in the source list.
function GrantedCatalog({management,open,release}:{management:Management;release?:string;open:(id:string)=>void}){
  const catalog=useContext(CatalogContext)
  const [modal,show]=useState(false)
  // Do not race the editor's revision checks with status polls for the same grant.
  const paused=modal||catalog?.schedule
  const result=useCatalog({management:paused?undefined:management})
  const rows=useMemo<CatalogRow[]>(()=>result?.rows.map(r=>({
    id:r.id,name:r.name,branch:r.branch,commit:r.rev,label:r.reason,
    status:r.s===0?'ready':r.s===1?'running':r.s===2?'attention':undefined,
  }))??management.repositories.map(id=>({id,name:id,branch:'',commit:''})),[result,management])
  const [previous,hold]=useState<CatalogRow[]>()
  useEffect(()=>{if(!paused&&result)hold(rows)},[paused,result,rows])
  return <RepositoryCatalog release={release} items={paused&&previous?previous:rows} management={management} onOpen={open} onModal={show}/>
}

export function WorkspaceRepositories({management,onAdd,selection,detail,release}:Props){
  const context=useContext(CatalogContext)
  const [selected,open]=useState(selection)
  const [published,publish]=useState<SavedSetup|null|undefined>(onAdd?undefined:null)
  const [sourceFailure,fail]=useState(false)
  useEffect(()=>{
    if(!onAdd)return
    let current=true
    void publishedSelection().then(value=>{
      if(current)publish(value.repositories.length?value:null)
    },e=>{
      if(current){fail(e instanceof Error&&e.message!=='FORBIDDEN');publish(null)}
    })
    return ()=>{current=false}
  },[!!onAdd])
  useEffect(()=>{if(context?.schedule||context?.query)open(undefined)},[context?.schedule,context?.query])
  if(selected&&management&&!context?.schedule)return <div className="catalog-management">
    <Button variant="ghost" onClick={()=>open(undefined)}><ArrowLeft/>仓库</Button>
    {detail(selected)}
  </div>
  if(published===undefined)return null
  if(published)return <PublishedCatalog release={release} saved={published} rows={restoreManifest(published)} management={management}
    onRemove={async index=>{await removePublished(published,index)}}
    actions={management?.repositories.length?<Button variant="outline" onClick={()=>open(management.repositories[0])}><GitBranch/>分支管理</Button>:null}/>
  if(management?.repositories.length)return <GrantedCatalog release={release} management={management} open={open}/>
  return <>
    <EmptyState title={sourceFailure?'仓库清单读取失败':onAdd?'暂无仓库':'未授权仓库管理'} description="" onAdd={onAdd}/>
    <ScheduleUnavailable/>
  </>
}
