import {OpenArchitecture} from '../pages/architecture/OpenArchitecture'
import {RepositoryMap} from '../pages/repositories/atlas/RepositoryMap'
import {matchingPin,type Destination} from '../pages/repositories/atlas/atlasModel'
import {DirectoryScope} from '../pages/repositories/DirectoryScope'
import {directoryFields} from '../api/directoryScope'
import {useEffect,useMemo,useRef,useState} from 'react'
import {Database,FileDown,FolderGit2,GitBranch,LayoutGrid,Table2,Trash2,Waypoints} from 'lucide-react'
import EmptyState from '@/components/kokonutui/empty-state'
import {Button} from '@/preview/ui/button'
import {Checkbox} from '@/preview/ui/checkbox'
import {Dialog,DialogContent,DialogDescription,DialogFooter,DialogTitle} from '@/preview/ui/dialog'
import {Input} from '@/preview/ui/input'
import {Select,SelectContent,SelectItem,SelectTrigger,SelectValue} from '@/preview/ui/select'
import {manifest,ManifestButtons,type ManifestItem} from '../pages/repositories/RepositoryManifest'
import {validBranch} from '../pages/repositories/sync'
import {RepositoryPages,pageSize,pageStart} from '../pages/repositories/RepositoryPages'
import '../pages/repositories/published-catalog.css'
import {CatalogDetail} from '../pages/repositories/PublishedCatalog'
import {trackedRepositories,pins,repositoryKey,type ManagedRepository} from './local'
import {RepositorySync} from './RepositorySync'
import {registerCrossReferenceJump} from './CrossReferences'
import {repositoryViewKey} from './storage'
import {indexFailure} from './indexJobs'
import './catalog.css'

type Job={name:string;url?:string;branch:string;commit:string;step:string;status:string;files?:number;approvedFiles?:number;navigationFiles?:number;error?:string}
type Pin=Pick<Job,'name'|'url'|'branch'|'commit'>
const jobKey=(ref:Pin)=>JSON.stringify([repositoryKey(ref),ref.branch,ref.commit])
// The tab stores only an exact lookup key. A live grant must supply the pin itself.
const locationKey=(view:string,pin:Pin)=>JSON.stringify([view,repositoryKey(pin),pin.branch,pin.commit])
function readLocation(){
  try{return sessionStorage.getItem(repositoryViewKey)}catch{return null}
}
type Props={
  jobs?:Job[]
  onRefresh?:()=>void
  onScope?:(row:ManifestItem,dirs:string[])=>Promise<void>
  onIndex?:(name:string,branch:string,url?:string)=>void
  rows:ManifestItem[]
  save:(rows:ManifestItem[])=>boolean
  onAdd:()=>void
  onImport?:(items:ManifestItem[])=>void
  view:string
  onView?:(view:string)=>void
  query?:{text:string}
}
const filters={repositories:'全部',issues:'需处理',synced:'已同步',updating:'更新中'}
const filterOf=(view:string)=>Object.hasOwn(filters,view)?view:'repositories'

function download(rows:ManifestItem[]){
  const url=URL.createObjectURL(new Blob([manifest(rows)],{type:'application/json'}))
  const link=document.createElement('a')
  link.href=url
  link.download='triAI.repositories.json'
  try{link.click()}finally{window.setTimeout(()=>URL.revokeObjectURL(url),1000)}
}

export function BrowserCatalog({rows,save,onAdd,onImport,view,onView,query,jobs=[],onIndex,onScope,onRefresh}:Props){
  const [text,search]=useState(query?.text??'')
  const [layout,setLayout]=useState<'table'|'cards'|'graph'>('table')
  const [filter,setFilter]=useState(filterOf(view))
  const [selection,pick]=useState<Set<ManifestItem>>(new Set())
  const [removing,confirm]=useState<ManifestItem[]>([])
  const [branch,editBranch]=useState<string>()
  const [offset,page]=useState(0)
  const [notice,notify]=useState('')
  const [location,setLocation]=useState(()=>query?null:readLocation())
  const [jump,setJump]=useState<{path:string;line:number;endLine?:number}>()
  function open(pin?:Pin){
    setJump(undefined)
    const key=pin?locationKey(view,pin):null
    setLocation(key)
    try{
      if(key===null)sessionStorage.removeItem(repositoryViewKey)
      else sessionStorage.setItem(repositoryViewKey,key)
    }catch{/* Browsing still works when tab storage is disabled. */}
  }
  const [access,grant]=useState<Map<string,ManagedRepository>>(new Map())
  const [offline,setOffline]=useState(false)
  const [attempt,retry]=useState(0)
  const [authError,report]=useState('')
  const [restoring,restore]=useState(true)
  const unique=useMemo(()=>{
    const count=new Map<string,number>()
    for(const row of rows){
      const key=repositoryKey(row)
      count.set(key,(count.get(key)??0)+1)
    }
    return count
  },[rows])
  useEffect(()=>{
    let active=true
    grant(new Map())
    report('')
    setOffline(false)
    const tracked=rows.filter(row=>unique.get(repositoryKey(row))===1)
      .map(({name,branches,url})=>({name,branches,...(url?{url}:{})}))
    restore(!!tracked.length)
    if(tracked.length)void trackedRepositories(tracked).then(repos=>{
      if(active)grant(new Map(repos.filter(repo=>unique.get(repositoryKey(repo))===1).map(repo=>[repositoryKey(repo),repo])))
    }).catch(()=>{if(active)setOffline(true)}).finally(()=>{if(active)restore(false)})
    return ()=>{active=false}
  },[unique,rows,attempt])
  function clearSelection(){pick(new Set());page(0)}
  useEffect(()=>{if(query)open();setFilter(filterOf(view));search(query?.text??'');clearSelection()},[view,query])
  useEffect(()=>{pick(new Set());confirm([]);editBranch(undefined)},[rows])
  function changeFilter(next:string){
    setFilter(next)
    clearSelection()
    onView?.(next)
  }
  function exportRows(items:ManifestItem[]){
    try{download(items);notify('已生成 JSON 清单')}
    catch{notify('导出失败，请检查仓库地址与分支')}
  }
  const term=text.trim().toLowerCase()
  const jobMap=useMemo(()=>new Map(jobs.map(job=>[jobKey(job),job])),[jobs])
  const refs=useMemo(()=>new Map(rows.map(row=>[row,pins(row,access)])),[rows,access])
  function state(row:ManifestItem){
    const list=refs.get(row)??[]
    const statuses=list.map(ref=>jobMap.get(jobKey(ref))?.status)
    if(statuses.includes('running'))return 'updating'
    if(list.length===row.branches.length&&statuses.every(status=>status==='done'))return 'synced'
    return 'issues'
  }
  function indexStatus(row:ManifestItem,ref?:Pin){
    if(!ref){
      if(restoring)return null
      if(unique.get(repositoryKey(row))!==1)return <span className="catalog-status">仓库重复</span>
      if(offline)return <Button size="sm" variant="outline" onClick={()=>retry(n=>n+1)}>重新连接</Button>
      return <span className="catalog-status">{access.has(repositoryKey(row))?'未找到跟踪分支':'未关联仓库副本'}</span>
    }
    const job=ref&&jobMap.get(jobKey(ref))
    if(job?.status==='running')return <span className="catalog-status" data-status="running">{job.step}</span>
    if(job?.status==='done'){
      const label=job.files===0?'未收录文本':'已完成'
      return <span className="catalog-status" data-status={job.files===0?'empty':'ready'}>
        {label}{job.files!==undefined&&job.files>0?' · '+job.files.toLocaleString()+' 个文件':''}
      </span>
    }
    if(job?.error==='NO_SOURCES')return <span className="catalog-status">{indexFailure(job.error)}</span>
    if(job?.status==='failed'||onIndex)return <span className="grid gap-1 justify-items-start">
      {job?.status==='failed'&&<small role="alert">{indexFailure(job.error??'BUILD')}</small>}
      {onIndex&&<Button size="sm" variant="outline" onClick={()=>ref.url?onIndex(ref.name,ref.branch,ref.url):onIndex(ref.name,ref.branch)}>
        <Database/>{job?.status==='failed'?'重试索引':'构建索引'}</Button>}
    </span>
    return <span className="catalog-status">{job?.step||'尚未索引'}</span>
  }
  const visible=rows.filter(row=>(filter==='repositories'||state(row)===filter)&&
    (!term||[row.name,row.url,...row.branches].some(part=>part?.toLowerCase().includes(term))))
  const start=Math.min(offset,pageStart(visible.length-1))
  const selected=new Set(visible.filter(row=>selection.has(row)))
  const all=!!visible.length&&visible.length===selected.size
  const schedule=view==='schedule'
  useEffect(()=>registerCrossReferenceJump(target=>{
    if(restoring||offline||schedule||!target.repoId)return false
    const id=repositoryKey(target)
    if(access.get(id)?.repoId!==target.repoId)return false
    for(const [row,available] of refs){
      if(repositoryKey(row)!==id)continue
      const pin=available.find(item=>item.branch===target.branch&&item.commit===target.commit)
      if(!pin)return false
      open(pin)
      setJump({path:target.path,line:target.line,endLine:target.endLine})
      return true
    }
    return false
  }),[access,refs,restoring,offline,schedule,view])
  const detail=useMemo(()=>{
    if(!location||restoring||offline||schedule)return
    for(const [row,available] of refs){
      const pin=available.find(item=>locationKey(view,item)===location)
      if(pin)return {row,available,pin}
    }
  },[location,restoring,offline,schedule,refs,view])
  useEffect(()=>{
    if(location&&!restoring&&!offline&&!detail)open()
  },[location,restoring,offline,detail])
  const route=useRef({location,rows,view})
  route.current={location,rows,view}
  async function synced(target:{name:string;url?:string;branch:string},commit?:string){
    onRefresh?.()
    if(!commit)return
    const id=repositoryKey(target)
    const row=rows.find(item=>repositoryKey(item)===id)
    if(!row||unique.get(id)!==1)return
    const repos=await trackedRepositories([{...target,branches:row.branches}])
    if(route.current.rows!==rows||route.current.location!==location||route.current.view!==view)return
    const repo=repos.find(item=>repositoryKey(item)===id)
    if(!repo?.branches.some(ref=>ref.name===target.branch&&ref.commit===commit))throw Error('STALE')
    grant(previous=>new Map(previous).set(id,repo))
    if(detail&&repositoryKey(detail.pin)===id&&detail.pin.branch===target.branch)open({...detail.pin,commit})
  }
  function scopeAction(row:ManifestItem){
    if(!onScope)return null
    const id=repositoryKey(row)
    const managed=access.get(id)
    return <DirectoryScope key={id} disabled={!managed}
      items={[{id,name:row.name,includeDirs:managed?.includeDirs??row.includeDirs}]} action="保存并重建"
      save={async(_,dirs)=>{
        if(route.current.rows!==rows)throw Error('STALE')
        await onScope(row,dirs)
        if(route.current.rows!==rows)throw Error('STALE')
        const {name,url,branches}=row
        if(!save(rows.map(item=>item===row?{name,url,branches,...directoryFields(dirs)}:item)))throw Error()
        notify('索引范围已更新')
      }}/>
  }
  function onAtlasOpen(target:Destination){
    if(restoring||offline||schedule)return false
    const match=matchingPin([...refs.values()].flat(),target)
    if(!match)return false
    open(match)
    setJump({path:target.path,line:target.line,endLine:target.endLine})
    return true
  }
  if(detail){
    const {pin,available}=detail
    const sourcePin={...pin,jump,onAtlasOpen}
    return <CatalogDetail key={JSON.stringify(pin)} pin={sourcePin}
      branches={available.map(item=>item.branch)} onBranch={branch=>{
        const next=available.find(item=>item.branch===branch)
        if(next)open(next)
      }}
      back={()=>open()} indexed={jobMap.get(jobKey(pin))?.status==='done'?jobMap.get(jobKey(pin))?.files:undefined}
      actions={<>
        {jobMap.get(jobKey(pin))?.status!=='done'&&<span role="status">{indexStatus(detail.row,pin)}</span>}
        {scopeAction(detail.row)}
        <RepositorySync detail targets={[pin]} updated={synced}/>
      </>}/>
  }
  if(schedule){
    const targets=[...refs.values()].flat()
    const missing=rows.reduce((n,row)=>n+row.branches.length,0)-targets.length
    return <div className="published-catalog browser-catalog triai-plan-sheet grid gap-4">
      {!rows.length?<EmptyState title="添加仓库后即可安排同步" description="" onAdd={onAdd}/>:
        restoring?<p role="status">正在读取跟踪分支…</p>:<>
          {(offline||missing>0)&&<div className="plan-actions">
            <span role="alert">{offline?'无法读取仓库副本':missing+' 个跟踪分支暂不可用'}</span>
            <Button variant="outline" onClick={()=>retry(n=>n+1)}>重新读取</Button>
            <Button variant="ghost" onClick={()=>onView?.('repositories')}>查看仓库</Button>
          </div>}
          {!!targets.length&&<RepositorySync targets={targets} updated={synced}/>}
        </>}
    </div>
  }
  if(!rows.length)return <><OpenArchitecture label="只读知识包"/><EmptyState title="暂无仓库" description="" onAdd={onAdd}/></>
  return <div className="published-catalog browser-catalog">
    <div className="catalog-top">
      <h1>仓库 <small>{rows.length}</small></h1>
      <div className="catalog-actions">
        <OpenArchitecture label="只读知识包"/>
        <ManifestButtons rows={[]} load={onImport} disabled={false}/>
        {!!rows.length&&<Button variant="outline" onClick={()=>exportRows(rows)}><FileDown/>导出 JSON</Button>}
      </div>
    </div>
    {authError&&<p role="alert">{authError}</p>}
        <div className="catalog-toolbar">
          <Input aria-label="搜索仓库" placeholder="搜索仓库、地址或分支" value={text}
            onChange={e=>{search(e.currentTarget.value);clearSelection()}}/>
          <Select value={filter} onValueChange={changeFilter}>
            <SelectTrigger aria-label="索引状态"><SelectValue/></SelectTrigger>
            <SelectContent>{Object.entries(filters).map(([id,name])=><SelectItem key={id} value={id}>{name}</SelectItem>)}</SelectContent>
          </Select>
          <div className="catalog-views" role="group" aria-label="仓库视图">
            <Button aria-pressed={layout==='table'} variant={layout==='table'?'secondary':'ghost'} onClick={()=>setLayout('table')}><Table2/>表格</Button>
            <Button aria-pressed={layout==='cards'} variant={layout==='cards'?'secondary':'ghost'} onClick={()=>setLayout('cards')}><LayoutGrid/>卡片</Button>
            <Button aria-pressed={layout==='graph'} variant={layout==='graph'?'secondary':'ghost'} onClick={()=>setLayout('graph')}><Waypoints/>关系图</Button>
          </div>
        </div>
        {!visible.length?<div className="browser-blank">
          <p role="status">没有符合条件的仓库</p>
          <Button variant="outline" onClick={()=>{search('');changeFilter('repositories')}}>清除筛选</Button>
        </div>:layout==='graph'?(restoring?<p role="status">正在读取仓库…</p>:offline?
          <Button variant="outline" onClick={()=>retry(n=>n+1)}>重新连接仓库</Button>:
          <RepositoryMap query={text} pins={visible.flatMap(row=>refs.get(row)??[])} onOpen={onAtlasOpen}/>):<>
          <div className="catalog-selection">
            <Checkbox aria-label="全选" checked={all||!!selected.size&&'indeterminate'} onCheckedChange={checked=>pick(new Set(checked?visible:[]))}/>
            <span>{selected.size?'已选 '+selected.size:'全选 '+visible.length}</span>
            {!!selected.size&&<>
              {selected.size===1&&scopeAction([...selected][0])}
              <Button size="sm" variant="ghost" onClick={()=>editBranch('')}><GitBranch/>切换分支</Button>
              <Button size="sm" variant="ghost" onClick={()=>exportRows(rows.filter(row=>selected.has(row)))}><FileDown/>导出所选 JSON</Button>
              <Button size="sm" variant="ghost" onClick={()=>confirm([...selected])}><Trash2/>移除所选</Button>
              <Button size="sm" variant="ghost" onClick={()=>pick(new Set())}>清除选择</Button>
            </>}
          </div>
          {layout==='table'&&<div className="catalog-line catalog-labels" aria-hidden="true">
            <span/><span>仓库</span><span>跟踪分支</span><span>索引状态</span>
          </div>}
          <div data-view={layout} role="list" aria-label="仓库列表">
            {visible.slice(start,start+pageSize).map((row,i)=>{
              const matches=refs.get(row)??[]
              const ref=matches.find(item=>jobMap.get(jobKey(item))?.status==='running')
                ??matches.find(item=>{
                  const job=jobMap.get(jobKey(item))
                  return job?.status!=='done'&&job?.error!=='NO_SOURCES'
                })??matches.find(item=>jobMap.get(jobKey(item))?.error==='NO_SOURCES')??matches[0]
              return <div className="catalog-line" role="listitem" key={start+i} data-picked={selected.has(row)}>
              <Checkbox aria-label={'选择 '+row.name} checked={selected.has(row)} onCheckedChange={checked=>{
                const next=new Set(selected)
                if(checked)next.add(row)
                else next.delete(row)
                pick(next)
              }}/>
              <span className="catalog-name"><FolderGit2/><span className="browser-name">
                <bdi>{row.name}</bdi>
                {ref&&<span className="catalog-source">
                  <Button type="button" variant="ghost" aria-label={'浏览源码 '+row.name} onClick={()=>open(ref)}/>
                  <small title={ref.commit}>{ref.commit.slice(0,7)}</small>
                </span>}
              </span></span>
              <span className="catalog-branch"><GitBranch/><bdi title={row.branches.join('、')}>{row.branches.join('、')}</bdi></span>
              <span className="browser-index">{indexStatus(row,ref)}</span>
              <Button size="icon-sm" variant="ghost" aria-label={'移除 '+row.name} onClick={()=>confirm([row])}><Trash2/></Button>
            </div>})}
          </div>
          <RepositoryPages start={start} total={visible.length} show={page}/>
        </>}
    {notice&&<p role="status">{notice}</p>}
    <Dialog open={branch!==undefined} onOpenChange={open=>{if(!open)editBranch(undefined)}}>
      <DialogContent>
        <DialogTitle>切换分支</DialogTitle>
        <DialogDescription>已选 {selected.size} 个仓库</DialogDescription>
        <Input aria-label="跟踪分支" placeholder="例如 main" value={branch??''} onChange={e=>editBranch(e.target.value)}/>
        {branch&&!validBranch(branch)&&<small role="alert">请输入有效的 Git 分支名称</small>}
        <DialogFooter>
          <Button variant="outline" onClick={()=>editBranch(undefined)}>取消</Button>
          <Button disabled={!branch||!validBranch(branch)||!selected.size} onClick={()=>{
            if(!branch||!validBranch(branch))return
            const saved=save(rows.map(row=>selected.has(row)?{...row,branches:[branch]}:row))
            editBranch(undefined)
            notify(saved?'已更新清单中的跟踪分支':'')
          }}>确认替换</Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
    <Dialog open={!!removing.length} onOpenChange={open=>{if(!open)confirm([])}}>
      <DialogContent>
        <DialogTitle>从清单移除 {removing.length} 个仓库？</DialogTitle>
        <DialogDescription>保留源文件和远程仓库</DialogDescription>
        <ul className="browser-removal">
          {removing.slice(0,6).map((row,index)=><li key={index}>
            <bdi>{row.name}</bdi><small>{row.branches.join('、')}</small>
          </li>)}
          {removing.length>6&&<li>另有 {removing.length-6} 个仓库</li>}
        </ul>
        <DialogFooter>
          <Button variant="outline" onClick={()=>confirm([])}>取消</Button>
          <Button variant="destructive" disabled={restoring} onClick={async()=>{
            const removed=new Set(removing)
            const bound=removing.filter(row=>access.has(repositoryKey(row))||(offline&&unique.get(repositoryKey(row))===1))
            const names=bound.filter(row=>row.url===null).map(row=>row.name)
            const urls=bound.flatMap(row=>row.url?[row.url]:[])
            if(bound.length)try{
              const res=await fetch('/__triai/revoke',{method:'POST',headers:{'Content-Type':'application/json','x-triai-dev':'1'},body:JSON.stringify({names,urls})})
              if((await res.json()).result!==true)throw Error()
            }catch{confirm([]);report('未能移除仓库，请重试');return}
            if(!save(rows.filter(row=>!removed.has(row)))){confirm([]);notify('');return}
            pick(new Set());confirm([]);notify('')
          }}>确认移除</Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  </div>
}
