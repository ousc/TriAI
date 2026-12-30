import {lazy,Suspense,useEffect,useRef,useState} from 'react'
import {FolderGit2,Layers3,LayoutGrid,Table2,Waypoints} from 'lucide-react'
import {PreviewShell} from '../ui/layout/PreviewShell'
import {Button} from '@/preview/ui/button'
import {Input} from '@/preview/ui/input'
import type {Destination} from '../pages/repositories/atlas/atlasModel'
import {PublicChat} from './PublicChat'
import {decodeKnowledge,type Knowledge} from '../pages/architecture/knowledge'
import '../pages/architecture/architecture.css'
import '../pages/repositories/published-catalog.css'
import './public-workspace.css'

const KnowledgeView=lazy(()=>import('../pages/architecture/KnowledgeView').then(module=>({default:module.KnowledgeView})))
type Row={repo:string;commit:string;fileCount:number;web?:string}
type Catalog={release:string;repositories:Row[];atlasBytes?:number}
type Focus={location?:Destination;repo:string;tab:'code'|'architecture'}
type Progress={loaded:number;total:number;stage:'下载中'|'正在校验'|'正在解析'}
const views=[['table','表格',Table2],['cards','卡片',LayoutGrid],['graph','关系图',Waypoints]] as const
const count=new Intl.NumberFormat('zh-CN')
const oid=/^(?:[a-f0-9]{40}|[a-f0-9]{64})$/

async function catalog(digest:string,signal:AbortSignal):Promise<Catalog>{
  if(!/^[a-f0-9]{64}$/.test(digest))throw Error('INVALID')
  const res=await fetch('./'+digest+'.repos.json',{credentials:'omit',redirect:'error',signal})
  if(!res.ok)throw Error('UNAVAILABLE')
  const data:Catalog=await res.json()
  if(!oid.test(data.release)||!Array.isArray(data.repositories)||!data.repositories.length||
    data.repositories.some(r=>typeof r.repo!=='string'||!r.repo||!oid.test(r.commit)||!Number.isSafeInteger(r.fileCount)||r.fileCount<0)||
    new Set(data.repositories.map(r=>r.repo)).size!==data.repositories.length)throw Error('INVALID')
  return data
}

async function download(digest:string,index:Catalog,signal:AbortSignal,report:(p:Progress)=>void){
  const response=await fetch('./'+digest+'.atlas.gz',{signal,credentials:'omit',mode:'same-origin',redirect:'error'})
  if(!response.ok||!response.body)throw Error('UNAVAILABLE')
  const total=index.atlasBytes||Number(response.headers.get('Content-Length'))||0
  let loaded=0,updated=0
  const stream=response.body.pipeThrough(new TransformStream<Uint8Array,Uint8Array>({
    transform(chunk,output){
      loaded+=chunk.byteLength
      if(performance.now()-updated>=100||loaded===total){
        updated=performance.now()
        report({loaded,total,stage:'下载中'})
      }
      output.enqueue(chunk)
    }
  }))
  const file=await new Response(stream).blob()
  report({loaded,total:loaded,stage:'正在校验'})
  const bytes=await crypto.subtle.digest('SHA-256',await file.arrayBuffer())
  if(Array.from(new Uint8Array(bytes),x=>x.toString(16).padStart(2,'0')).join('')!==digest)throw Error('INTEGRITY')
  signal.throwIfAborted()
  report({loaded,total:loaded,stage:'正在解析'})
  await new Promise<void>(resolve=>requestAnimationFrame(()=>resolve()))
  const snapshot=await decodeKnowledge(file)
  const pins=new Map(snapshot.repositories.map(row=>[row.repo,row]))
  if(snapshot.release!==index.release||pins.size!==index.repositories.length||index.repositories.some(row=>{
    const pin=pins.get(row.repo)
    return pin?.commit!==row.commit||pin.files.length!==row.fileCount
  }))throw Error('STALE')
  return snapshot
}

function Loading({progress}:{progress?:Progress}){
  const {loaded=0,total=0,stage}=progress??{}
  const percent=total?Math.min(100,Math.floor(loaded*100/total)):0
  const size=(n:number)=>(n/1048576).toFixed(1)+' MiB'
  return <div role="status" className="public-load">
    <strong>{stage?stage==='下载中'?'正在下载知识包':stage+'知识包':'正在读取仓库列表'}</strong>
    <progress aria-label="加载进度" value={total?percent:undefined} max={100}/>
    {progress&&<span>{size(loaded)}{total?' / '+size(total)+' · '+percent+'%':''}</span>}
  </div>
}

export function PublicWorkspace({digest}:{digest:string}){
  const [home,setHome]=useState(true)
  const [index,setIndex]=useState<Catalog>()
  const [snapshot,setSnapshot]=useState<Knowledge>()
  const [progress,report]=useState<Progress>()
  const [failed,fail]=useState(false)
  const [attempt,retry]=useState(0)
  const [view,choose]=useState<typeof views[number][0]>('table')
  const [focus,open]=useState<Focus>()
  const [query,search]=useState('')
  const input=useRef<HTMLInputElement>(null)
  const section=useRef<HTMLElement>(null)
  const scroll=useRef(0)
  const request=useRef<AbortController|null>(null)
  useEffect(()=>{
    const controller=new AbortController()
    const {signal}=controller
    // Defer the first fetch until after StrictMode's mount/cleanup cycle.
    queueMicrotask(()=>{
      if(!signal.aborted)catalog(digest,signal).then(rows=>{if(!signal.aborted)setIndex(rows)})
        .catch(()=>{if(!signal.aborted)fail(true)})
    })
    return ()=>{controller.abort();request.current?.abort()}
  },[digest,attempt])
  // Only explicit navigation can start the large transfer. Reuse one download
  // and decoded snapshot through every repository and map transition.
  function load(){
    if(!index||snapshot||request.current)return
    const controller=new AbortController()
    request.current=controller
    fail(false)
    report({loaded:0,total:index.atlasBytes??0,stage:'下载中'})
    download(digest,index,controller.signal,report).then(data=>{
      if(!controller.signal.aborted)setSnapshot(data)
    }).catch(()=>{if(!controller.signal.aborted)fail(true)}).finally(()=>{request.current=null})
  }
  function enter(repo:string,tab:Focus['tab'],location?:Destination){
    scroll.current=section.current?.scrollTop??0
    open({repo,tab,location})
    load()
  }
  function back(){
    open(undefined)
    if(view==='graph')choose('table')
    requestAnimationFrame(()=>section.current?.scrollTo(0,scroll.current))
  }
  function find(){
    setHome(false)
    back()
    requestAnimationFrame(()=>{input.current?.focus();input.current?.select()})
  }
  useEffect(()=>{
    function shortcut(e:KeyboardEvent){
      if((e.metaKey||e.ctrlKey)&&e.key.toLowerCase()==='k'){e.preventDefault();find()}
    }
    window.addEventListener('keydown',shortcut)
    return ()=>window.removeEventListener('keydown',shortcut)
  })
  const rows=index?.repositories??[]
  const keyword=query.trim().toLowerCase()
  const visible=rows.filter(row=>row.repo.toLowerCase().includes(keyword)||row.commit.includes(keyword))
  const waiting=failed?<div role="alert" className="public-load">{index?'知识包加载失败':'仓库列表加载失败'}
    <Button variant="outline" onClick={()=>{fail(false);if(index)load();else retry(n=>n+1)}}>重试</Button></div>:<Loading progress={progress}/>
  return <main className="workspace-shell startup-workspace public-workspace" data-glass="true" data-agent={home&&!focus?'chat':'repositories'} data-browser="true" aria-label="工作区">
    <PreviewShell browser current={home&&!focus?'chat':'repositories'} available={['chat','repositories','search']} counts={index?[0,0,0,rows.length]:undefined}
      title={focus?.repo} onNavigate={id=>{
        if(id==='search')return find()
        setHome(id!=='repositories')
        back()
      }} onSearch={find}/>
    <section ref={section} data-reader={!!focus}>
      <div className="dialoguePage" hidden={!home||!!focus}>
        <PublicChat snapshot={snapshot} ready={!!index} waiting={waiting} load={load}
          visit={location=>enter(location.repo,'code',location)} />
      </div>
      <Suspense fallback={waiting}>
      {home&&!focus?null:!index?waiting:focus?snapshot?<KnowledgeView key={JSON.stringify(focus)} snapshot={snapshot}
        initialRepo={focus.repo} initialTab={focus.tab} initialLocation={focus.location} onBack={back}/>:<>
        <Button variant="ghost" onClick={back}>返回仓库</Button>{waiting}</>:
        <div className="published-catalog">
          <div className="catalog-top"><h1>仓库 <small>{rows.length}</small></h1></div>
          <div className="catalog-toolbar">
            {view!=='graph'&&<Input ref={input} aria-label="搜索仓库" placeholder="搜索仓库或提交" value={query} onChange={e=>search(e.target.value)}/>}
            <div className="catalog-views" role="group" aria-label="仓库视图">
              {views.map(([id,label,Icon])=><Button key={id} aria-pressed={id===view} variant={id===view?'secondary':'ghost'}
                onClick={()=>{choose(id);if(id==='graph')load()}}><Icon/>{label}</Button>)}
            </div>
          </div>
          {view==='graph'?snapshot?<KnowledgeView snapshot={snapshot} initialTab="map" onBack={back}/>:waiting:
            <div data-view={view} role="list" aria-label="仓库列表">
              {view==='table'&&<div className="catalog-line catalog-labels" aria-hidden="true"><span>仓库名称</span><span>提交</span><span>文件数</span><span/></div>}
              {visible.map(({repo,commit,fileCount})=><div className="catalog-line" role="listitem" key={repo}>
                <Button className="catalog-name" variant="ghost" title={repo} onClick={()=>enter(repo,'code')}><FolderGit2/><bdi>{repo}</bdi></Button>
                <code title={commit}>{commit.slice(0,12)}</code>
                <span>{count.format(fileCount)}{view==='cards'?' 个文件':''}</span>
                <Button className="public-architecture" variant="ghost" aria-label={'系统架构 '+repo} onClick={()=>enter(repo,'architecture')}><Layers3/>系统架构</Button>
              </div>)}
              {!visible.length&&<p role="status">没有符合条件的仓库</p>}
            </div>}
        </div>}
      </Suspense>
    </section>
  </main>
}
