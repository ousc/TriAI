import {CatalogRows} from './CatalogRows'
import {OpenArchitecture} from '../architecture/OpenArchitecture'
import {RepositoryMap} from './atlas/RepositoryMap'
import {matchingPin,type Destination} from './atlas/atlasModel'
import {DirectoryScope} from './DirectoryScope'
import {canChangeDirectories,changeDirectories} from '../../api/setup'
import {createContext,useContext,useEffect,useMemo,useState,type ComponentProps,type ReactNode} from 'react'
import {CalendarClock,ChevronRight,FolderGit2,GitBranch,LayoutGrid,Waypoints,RefreshCw,Table2} from 'lucide-react'
import {Button as B} from '@/preview/ui/button'
import {Checkbox} from '@/preview/ui/checkbox'
import {Input} from '@/preview/ui/input'
import {Select,SelectTrigger,SelectContent,SelectValue,SelectItem} from '@/preview/ui/select'
import {RepositorySource} from '../documents/Source'
import {RepoAtlas} from './RepoAtlas'
import type {SavedSetup} from '../../api/setup'
import type {Management} from '@/api/repositoryManagement'
import {ManifestButtons,type ManifestItem} from './RepositoryManifest'
import {CatalogSchedule} from './CatalogSchedule'
import './published-catalog.css'

export type CatalogFilter='all'|'ready'|'running'|'attention'
type State=Exclude<CatalogFilter,'all'>
type Counts=Record<CatalogFilter,number>
export type CatalogControls={
  query?:{text:string;open?:boolean;commit?:string;branch?:string}
  filter?:CatalogFilter
  schedule?:boolean
  onCloseSchedule?:()=>void
  status?:readonly State[]
  onFilter?:(filter:CatalogFilter)=>void
  onSchedule?:()=>void
  onSync?:()=>Promise<void>
  onCounts?:(counts:Counts)=>void
}
export const CatalogContext=createContext<CatalogControls|undefined>(undefined)
const labels={all:'全部',ready:'已同步',running:'更新中',attention:'需处理'}
export function ScheduleUnavailable(){
  const catalog=useContext(CatalogContext)
  return catalog?.schedule?<p role="status">添加仓库后即可安排同步</p>:null
}
export type CatalogRow={id:string;name:string;branch:string;commit:string;status?:State;label?:string}
type Props={
  release?:string;items:readonly CatalogRow[];rows?:ManifestItem[];catalog?:CatalogControls;actions?:ReactNode
  management?:Management;onOpen?:(id:string)=>void;onSync?:()=>Promise<void>
  onModal?:(open:boolean)=>void
  onScope?:(index:number,dirs:string[])=>Promise<void>
  onRemove?:(index:number)=>Promise<void>
}
export function PublishedCatalog({saved,rows,...props}:Omit<Props,'items'>&{saved:SavedSetup}){
  const items=useMemo(()=>saved.repositories.map((row,i)=>({...row,id:String(i),status:'ready' as const})),[saved])
  return <RepositoryCatalog key={JSON.stringify(items.map(x=>[x.name,x.branch,x.commit]))} {...props} rows={rows} items={items}
    onScope={canChangeDirectories()?async(i,dirs)=>{await changeDirectories(i,saved.repositories[i],dirs)}:undefined}/>
}

// Key this boundary by the exact pin so a new revision never inherits the old file set.
type DetailProps=Omit<ComponentProps<typeof RepoAtlas>,'children'|'files'>&{emptyLabel?:string}
export function CatalogDetail({emptyLabel,...props}:DetailProps){
  const [files,setFiles]=useState<readonly string[]>([])
  return <RepoAtlas {...props} files={files}>
    {props.pin.commit?<RepositorySource pin={props.pin} onFiles={setFiles}/>:
      <p role="status">{emptyLabel||'尚未发布'}</p>}
  </RepoAtlas>
}

export function RepositoryCatalog({items,release,rows,catalog:specified,actions,management,onOpen,onSync,onRemove,onScope,onModal}:Props){
  const context=useContext(CatalogContext)
  const catalog=specified??context
  const [selected,pick]=useState<string[]>([])
  const [detail,inspect]=useState<{id?:string;name:string;commit?:string;branch?:string;jump?:Destination}>()
  const [query,search]=useState(catalog?.query?.text??'')
  useEffect(()=>{
    const target=catalog?.query
    search(target&&!target.open?target.text:'')
    pick([])
    inspect(target?.open?{name:target.text,commit:target.commit,branch:target.branch}:undefined)
  },[catalog?.query])
  useEffect(()=>{
    function receive(event:Event){
      const value=(event as CustomEvent).detail
      if(typeof value==='string'){search(value);pick([]);inspect(undefined)}
      else if(typeof value?.name==='string'){inspect(value);pick([])}
    }
    window.addEventListener('triai:catalog-search',receive)
    return ()=>window.removeEventListener('triai:catalog-search',receive)
  },[])
  const [local,filter]=useState<CatalogFilter>('all')
  const state=catalog?.filter??local
  const [layout,set]=useState<'table'|'cards'|'graph'>('table')
  const [busy,work]=useState(false)
  const [removed,retire]=useState(false)
  const [message,notify]=useState('')
  const [modal,show]=useState<{start?:string[];sync?:boolean}>()
  useEffect(()=>{onModal?.(!!modal)},[!!modal,onModal])
  const needle=query.trim().normalize().toLowerCase()
  const statuses=catalog?.status
  const {counts,visible}=useMemo(()=>{
    const counts:Counts={all:items.length,ready:0,running:0,attention:0}
    const visible=items.flatMap((row,index)=>{
      const status=statuses?.[index]??row.status
      if(status)counts[status]++
      if(state!=='all'&&status!==state)return []
      if(needle&&![row.name,row.commit,row.branch].some(text=>text.normalize().toLowerCase().includes(needle)))return []
      return [{...row,status}]
    })
    return {counts,visible}
  },[items,needle,state,statuses])
  const report=catalog?.onCounts
  useEffect(()=>{report?.(counts)},[report,counts.all,counts.ready,counts.running,counts.attention])
  useEffect(()=>{pick([]);if(!catalog?.query?.open)inspect(undefined)},[state])
  const selectedSet=new Set(selected)
  const all=!!visible.length&&visible.every(x=>selectedSet.has(x.id))
  const sync=onSync??catalog?.onSync
  async function command(task:()=>Promise<void>,success:string){
    if(busy)return
    work(true);notify('')
    try{await task();notify(success)}
    catch(e){
      const code=e instanceof Error?e.message:''
      if(code!=='CANCELLED')notify(code==='STALE'?'工作区已变更，请重新打开':'操作未完成')
    }finally{work(false)}
  }
  function toggle(id:string){pick(prev=>prev.includes(id)?prev.filter(v=>v!==id):[...prev,id])}
  function status(x:CatalogRow){return <span className="catalog-status" data-status={x.status}>{x.label??(x.status?labels[x.status]:'读取中')}</span>}
  function open(x:CatalogRow,card=false){return <span className="catalog-source">
    <B type="button" variant="ghost" aria-label={'详情 '+x.name} onClick={()=>inspect({id:x.id,name:x.name})}/>
    {card?<span className="catalog-detail">详情</span>:<ChevronRight aria-hidden/>}
  </span>}
  function checkbox(x:CatalogRow){return <Checkbox checked={selectedSet.has(x.id)} aria-label={x.name} onCheckedChange={()=>toggle(x.id)}/>}
  function name(x:CatalogRow){return <span className="catalog-name"><FolderGit2/><bdi title={x.name}>{x.name}</bdi></span>}
  function branch(x:CatalogRow){return <span className="catalog-branch"><GitBranch/><bdi title={x.branch}>{x.branch||'—'}</bdi></span>}
  function revision(x:CatalogRow){return <code title={x.commit}>{x.commit.slice(0,7)||'尚未发布'}</code>}
  const matching=detail?items.filter(row=>row.name===detail.name&&
    (detail.id===undefined||row.id===detail.id)&&(!detail.commit||detail.commit===row.commit)&&
    (!detail.branch||detail.branch===row.branch)):[]
  const current=matching.length===1?matching[0]:undefined
  if(catalog?.schedule)return <CatalogSchedule page management={management} close={()=>catalog.onCloseSchedule?.()}/>
  const schedule=modal&&<CatalogSchedule management={management} start={modal?.start} sync={modal?.sync}
    close={()=>show(undefined)}/>
  function scopeAction(id:string){
    const row=rows?.[Number(id)]
    if(!row||!onScope)return null
    return <DirectoryScope key={id} disabled={busy||removed} items={[{...row,id}]} action="保存并重建"
      save={async(item,dirs)=>{
        work(true)
        try{await onScope(Number(item.id),dirs);retire(true);pick([]);inspect(undefined);notify('索引已重建，重启后生效')}
        finally{work(false)}
      }}/>
  }
  function onAtlasOpen(target:Destination){
    const match=matchingPin(items,target)
    if(!match)return false
    inspect({id:match.id,name:match.name,commit:match.commit,branch:match.branch,jump:target})
    return true
  }
  if(current){
    const managed=!!(onOpen&&management?.repositories.includes(current.id))
    const pin={onAtlasOpen,jump:detail?.jump,name:current.name,branch:current.branch,commit:current.commit,
      ...(managed?{workspace:management?.workspace,repository:current.id}:{})}
    return <>
      <CatalogDetail key={JSON.stringify({...pin,jump:undefined})} pin={pin} branches={[pin.branch]}
        back={()=>inspect(undefined)} emptyLabel={current.label} actions={<>
          {scopeAction(current.id)}
          <B variant="outline" onClick={()=>show({start:managed?[current.id]:[]})}><CalendarClock/>添加计划</B>
          {managed&&<B variant="outline" onClick={()=>show({start:[current.id],sync:true})}><RefreshCw/>同步</B>}
          {managed&&<B variant="ghost" onClick={()=>onOpen?.(current.id)}><GitBranch/>分支管理</B>}
        </>}/>
      {schedule}
    </>
  }
  return <div className="published-catalog">
    <div className="catalog-top">
      <h1>仓库 <small>{counts.all}</small></h1>
      <div className="catalog-actions">
        <OpenArchitecture label="只读知识包"/>
        {actions}
        {rows&&<ManifestButtons rows={rows} disabled={false}/>}
        <B variant="outline" onClick={()=>catalog?.onSchedule?catalog.onSchedule():show({})}><CalendarClock/>同步计划</B>
        {(management||sync)&&<B variant="outline" disabled={busy} onClick={()=>{
          if(sync)void command(sync,'已提交同步')
          else show({start:[...management!.repositories],sync:true})
        }}><RefreshCw/>{management&&!onOpen&&!sync?'同步仓库':'同步全部'}</B>}
      </div>
    </div>
    {message&&<span role="status">{message}</span>}
    <div className="catalog-toolbar">
      <Input aria-label="搜索仓库" placeholder="搜索仓库" value={query} onChange={e=>{search(e.currentTarget.value);pick([])}}/>
      <Select value={state} onValueChange={v=>{const next=v as CatalogFilter;filter(next);catalog?.onFilter?.(next)}}>
        <SelectTrigger aria-label="索引状态"><SelectValue/></SelectTrigger>
        <SelectContent>{Object.entries(labels).map(([id,label])=><SelectItem key={id} value={id}>{label}</SelectItem>)}</SelectContent>
      </Select>
      <div className="catalog-views" role="group" aria-label="仓库视图">
        <B aria-pressed={layout==='table'} variant={layout==='table'?'secondary':'ghost'} onClick={()=>set('table')}><Table2/>表格</B>
        <B aria-pressed={layout==='cards'} variant={layout==='cards'?'secondary':'ghost'} onClick={()=>set('cards')}><LayoutGrid/>卡片</B>
        <B aria-pressed={layout==='graph'} variant={layout==='graph'?'secondary':'ghost'} onClick={()=>set('graph')}><Waypoints/>关系图</B>
      </div>
    </div>
    {layout==='graph'?(visible.length?<RepositoryMap pins={visible.map(pin=>onOpen&&management?.repositories.includes(pin.id)?
      {...pin,workspace:management.workspace,repository:pin.id}:pin)} release={release} onOpen={onAtlasOpen}/>:<p role="status">没有符合条件的仓库</p>):<>
    <div className="catalog-selection">
      <Checkbox aria-label="全选" disabled={!visible.length} checked={all} onCheckedChange={v=>pick(v?visible.map(x=>x.id):[])}/>
      <span>{selected.length?'已选 '+selected.length:'全选 '+visible.length}</span>
      {!!selected.length&&<>
        {management&&onOpen&&<>
          <B variant="ghost" size="sm" onClick={()=>show({start:selected,sync:true})}>同步</B>
          <B variant="ghost" size="sm" onClick={()=>show({start:selected})}>定时同步</B>
          {selected.length===1&&<B variant="ghost" size="sm" onClick={()=>onOpen(selected[0])}>切换分支</B>}
        </>}
        {selected.length===1&&scopeAction(selected[0])}
        {onRemove&&selected.length===1&&items.length>1&&<B variant="ghost" size="sm" disabled={busy||removed} onClick={()=>void command(async()=>{
          await onRemove(Number(selected[0]));retire(true);pick([])
        },'索引已重建，重启后生效')}>移除</B>}
        {rows&&<ManifestButtons rows={rows.filter((_,i)=>selectedSet.has(String(i)))} disabled={false}/>}
        <B variant="ghost" size="sm" onClick={()=>pick([])}>清除选择</B>
      </>}
    </div>
    {layout==='table'&&<div className="catalog-line catalog-labels" aria-hidden="true">
      <span/><span>仓库</span><span>跟踪分支</span><span>当前可查询</span><span>索引状态</span>
    </div>}
    {!visible.length&&<p role="status">没有符合条件的仓库</p>}
    <CatalogRows rows={visible} layout={layout} filter={JSON.stringify([state,needle])}>
      {x=>
        <div className="catalog-line" key={x.id} role="listitem" data-picked={selectedSet.has(x.id)}>
          {checkbox(x)}{name(x)}{branch(x)}{revision(x)}{status(x)}{open(x,layout==='cards')}
        </div>}
    </CatalogRows>
    </>}
    {schedule}
  </div>
}
