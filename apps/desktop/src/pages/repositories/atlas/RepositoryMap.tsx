import {LiveArchitecture,RepositoryArchitecture} from '../../architecture/RepositoryArchitecture'
import {useCallback,useContext,useEffect,useLayoutEffect,useMemo,useRef,useState} from 'react'
import {ArrowLeft,Focus,LayoutGrid,Map as MapIcon,Maximize2,Minimize2,Minus,Plus,Search} from 'lucide-react'
import {OrganizationBoard} from './OrganizationBoard'
import {Button} from '@/preview/ui/button'
import {Input} from '@/preview/ui/input'
import {Select,SelectContent,SelectItem,SelectTrigger,SelectValue} from '@/preview/ui/select'
import {loadAtlasData,readAtlasFile,type AtlasSnapshot} from '@/api/atlasData'
import {AssistantSession} from '../../assistant/Ask'
import {mountAtlas,type Frame,type Hint,type Selection} from './atlasCanvas.mjs'
import {mapPins,searchPaths,type OpenSource,type Pin} from './atlasModel'
import {AtlasEvidence,type ReadFile} from './AtlasEvidence'
import './repository-map.css'

type Props={pins:readonly Pin[];onOpen:OpenSource;release?:string;query?:string}

export function RepositoryMap({pins,onOpen,release,query=''}:Props){
  const [choices,choose]=useState(new Map<string,string>())
  const {selected,multi}=mapPins(pins,choices,query.trim().toLowerCase())
  const session=useContext(AssistantSession)
  // Catalog polling creates new objects. Only a change in authorized pins
  // invalidates the viewport and starts another initial read.
  const binding=JSON.stringify(selected.map(({name,branch,commit,url,workspace,repository})=>({name,branch,commit,url,workspace,repository})))
  const [data,set]=useState<AtlasSnapshot>()
  const [failed,fail]=useState(false)
  const [epoch,reload]=useState(0)
  const [poll,tick]=useState(0)
  useLayoutEffect(()=>{set(undefined);fail(false)},[binding,release,session,epoch])
  useEffect(()=>{
    const abort=new AbortController()
    const refresh=()=>tick(n=>n+1)
    let timer:number|undefined
    window.addEventListener('triai:build-links',refresh)
    window.addEventListener('triai:source-links',refresh)
    if(binding==='[]'){
      set({release:release??'',repositories:[],links:[],warnings:['尚无可查询的仓库版本']})
      return ()=>{window.removeEventListener('triai:build-links',refresh);window.removeEventListener('triai:source-links',refresh)}
    }
    void loadAtlasData({mapFocus:import.meta.env.MODE==='web'?'':undefined,pins:JSON.parse(binding),service:session?.service,workspace:session?.workspace,
      release,signal:abort.signal}).then(result=>{
      if(abort.signal.aborted)return
      set(result);fail(false)
      if(result.pending)timer=window.setTimeout(refresh,10000)
    },()=>{if(!abort.signal.aborted){set(undefined);fail(true)}})
    return ()=>{
      abort.abort();window.clearTimeout(timer)
      window.removeEventListener('triai:build-links',refresh)
      window.removeEventListener('triai:source-links',refresh)
    }
  },[binding,session,release,epoch,poll])
  const readFile=useCallback<ReadFile>(file=>{
    const pin=data?.repositories.find(r=>r.repo===file.repo&&r.commit===file.commit)
    return readAtlasFile({...file,branch:pin?.branch,url:pin?.url,service:session?.service,workspace:session?.workspace,release})
  },[data,session,release])
  const retry=()=>reload(n=>n+1)
  return <>
    {!!multi.length&&<div className="atlas-import">
      {multi.map(options=>{
        const name=options[0].name
        return <Select key={name} value={selected.find(p=>p.name===name)?.branch}
          onValueChange={value=>choose(old=>new Map(old).set(name,value))}>
          <SelectTrigger aria-label={name+' 分支'}><SelectValue/></SelectTrigger>
          <SelectContent>{options.map(p=><SelectItem key={p.branch} value={p.branch}>{name} · {p.branch}</SelectItem>)}</SelectContent>
        </Select>
      })}
    </div>}
    {!data?.repositories.length?<div className="atlas-blank" role="status">
    {failed?'仓库地图读取失败':data?data.warnings.join(' · ')||'没有可查看的仓库':'正在读取仓库地图…'}
    {(failed||data)&&<Button variant="ghost" onClick={retry}>重新读取</Button>}
  </div>
    :<MapView livePins={selected} readFile={readFile} snapshot={data} onOpen={target=>onOpen({...target,
      branch:selected.find(p=>p.name===target.repo&&p.commit===target.commit)?.branch})}/>}
  </>
}

export function MapView({snapshot:source,onOpen,readFile,livePins}:{livePins?:readonly Pin[];readFile:ReadFile;snapshot:AtlasSnapshot;onOpen:OpenSource}){
  const [hidden,hide]=useState(new Set<string>())
  const snapshot=useMemo(()=>{
    const repositories=source.repositories.filter(r=>!hidden.has(r.repo))
    if(!repositories.length||repositories.length===source.repositories.length)return source
    return {...source,repositories,links:source.links.filter(e=>!hidden.has(e.source)&&!hidden.has(e.target))}
  },[source,hidden])
  const canvas=useRef<HTMLCanvasElement>(null)
  const atlas=useRef<ReturnType<typeof mountAtlas>|null>(null)
  const [query,search]=useState('')
  const [grouped,showGroups]=useState(false)
  const [boardZoom,setBoardZoom]=useState<number>()
  const [boardFit,setBoardFit]=useState(1)
  const zoom=boardZoom??boardFit
  const [expanded,expand]=useState(false)
  const [architecture,openArchitecture]=useState<string>()
  const [frame,update]=useState<Frame>({zoom:100,path:'',back:false})
  const [hint,tooltip]=useState<Hint|null>(null)
  const [selection,inspect]=useState<Selection|null>(null)
  const [results,found]=useState<ReturnType<typeof searchPaths>>([])
  const [unavailable,setUnavailable]=useState(false)
  const [revision,step]=useState(0)
  const links=snapshot.links
  const focus=selection?.node?.repo??frame.repo
  const detailPins=JSON.stringify(livePins?.filter(p=>snapshot.repositories.some(r=>r.repo===p.name)))
  useEffect(()=>{
    if(import.meta.env.MODE!=='web'||!focus||!detailPins)return
    const controller=new AbortController()
    const timer=window.setTimeout(()=>{
      void loadAtlasData({pins:JSON.parse(detailPins),mapFocus:focus,signal:controller.signal}).then(data=>{
        const row=data.repositories.find(r=>r.repo===focus)
        if(!row||controller.signal.aborted)return
        atlas.current?.detail(focus,row.files,data.links)
        inspect(old=>{
          const node=old?.node
          if(!node||node.repo!==focus)return old
          const matches=(path:string)=>node.type==='file'?node.path===path:path.startsWith(node.path)
          return {...old,items:data.links.filter(e=>e.source===focus&&matches(e.from)||e.target===focus&&matches(e.to))}
        })
      }).catch(()=>{if(!controller.signal.aborted)setUnavailable(true)})
    },150)
    return ()=>{clearTimeout(timer);controller.abort()}
  },[focus,detailPins,snapshot])
  useLayoutEffect(()=>{
    const element=canvas.current
    if(!element||!element.getContext('2d')){setUnavailable(true);return}
    tooltip(null)
    const map=mountAtlas(element,snapshot,{
      frame:f=>update(old=>old.repo===f.repo&&old.zoom===f.zoom&&old.path===f.path&&old.back===f.back?old:f),
      hint:tooltip,select:value=>{inspect(value);if(value)step(n=>n+1)},
    })
    atlas.current=map
    return ()=>{map.dispose();atlas.current=null}
  },[snapshot])
  useLayoutEffect(()=>{
    inspect(null)
    atlas.current?.filter(links,false,false)
  },[snapshot,links])

  useEffect(()=>{
    found([])
    if(!query.trim())return
    const timer=window.setTimeout(()=>found(searchPaths(snapshot,query)),100)
    return ()=>window.clearTimeout(timer)
  },[query,snapshot])
  function go({repo,path}:{repo:string;path:string}){
    search('')
    if(grouped&&!path){selectRepository(repo);return}
    showGroups(false)
    atlas.current?.go(repo,path)
    canvas.current?.focus()
  }
  function close(){inspect(null);atlas.current?.dismiss()}
  function selectRepository(repo:string){
    const entry=snapshot.repositories.find(r=>r.repo===repo)
    if(!entry)return
    step(n=>n+1)
    inspect({label:repo,node:{name:repo,repo,type:'repo',path:'',n:entry.fileCount??entry.files.length},
      items:links.filter(e=>e.source===repo||e.target===repo)})
  }
  function scale(factor:number){
    if(grouped)setBoardZoom(Math.max(.15,Math.min(3,zoom*factor)))
    else atlas.current?.scale(factor)
  }
  function openStack(repo:string){
    expand(false)
    openArchitecture(repo)
  }
  const active=architecture&&snapshot.repositories.find(r=>r.repo===architecture)
  const pin=active&&livePins?.find(p=>p.name===active.repo&&p.commit===active.commit)
  const options=snapshot.repositories.map(r=><SelectItem key={r.repo} value={r.repo}>{r.repo}</SelectItem>)
  return <>
    {active&&<div className="map-architecture">
      <div className="ar-row">
        <Button size="sm" variant="ghost" onClick={()=>openArchitecture(undefined)}><ArrowLeft/>仓库地图</Button>
        <strong>系统架构</strong>
        <Select value={active.repo} onValueChange={openArchitecture}>
          <SelectTrigger aria-label="切换架构仓库"><SelectValue/></SelectTrigger>
          <SelectContent>{options}</SelectContent>
        </Select>
        <small>{active.commit.slice(0,12)}</small>
      </div>
      {pin?<LiveArchitecture key={JSON.stringify(pin)} pin={pin} files={active.files} onOpen={onOpen}/>:
        <RepositoryArchitecture key={JSON.stringify([active.repo,active.commit])} snapshot={snapshot} repo={active.repo} onOpen={onOpen}/>}
    </div>}
    <div className="repo-map" style={active?{display:'none'}:undefined} data-expanded={expanded} data-grouped={grouped} onKeyDown={e=>{
    if(e.key==='Escape'){
      if(query)search('')
      else if(selection)close()
      else expand(false)
    }
  }}>
    <canvas ref={canvas} aria-label="仓库地图，方向键平移，加减键缩放，回车进入" tabIndex={grouped?-1:0}
      aria-hidden={grouped} onFocus={()=>search('')}/>
    {grouped?<OrganizationBoard snapshot={snapshot} selected={selection?.node?.repo} select={selectRepository}
      zoom={boardZoom} fit={setBoardFit} hide={name=>hide(old=>new Set(old).add(name))}/>:
      unavailable&&<p className="atlas-blank">当前环境不支持画布，请切换视图。</p>}
    <div className="repo-map-head">
      <div className="repo-map-search repo-map-group">
        {!grouped&&frame.back?<Button variant="ghost" size="icon-sm" aria-label="地图后退" onClick={()=>atlas.current?.back()}><ArrowLeft/></Button>:<Search/>}
        <Input aria-label="搜索仓库、目录或文件" placeholder="搜索仓库、目录或文件" type="search"
          value={query} onChange={e=>search(e.currentTarget.value)} onKeyDown={e=>{
            if(e.key==='Enter'&&results.length)go(results[0])
          }}/>
        {snapshot!==source&&<Button variant="ghost" size="sm" onClick={()=>hide(new Set())}>显示全部</Button>}
        {!!results.length&&<div className="repo-map-results">
          {results.map(item=><Button key={JSON.stringify(item)} variant="ghost" onClick={()=>go(item)}>
            {item.repo}{item.path&&' / '+item.path}
          </Button>)}
        </div>}
      </div>
      <div className="repo-map-actions">
        <Button variant="ghost" size="sm" title={grouped?'仓库地图':'分组视图'} aria-pressed={grouped}
          onClick={()=>{close();tooltip(null);showGroups(!grouped)}}>
          {grouped?<MapIcon/>:<LayoutGrid/>}切换视图
        </Button>
        <Button variant="ghost" size="sm" onClick={()=>expand(!expanded)}>
          {expanded?<Minimize2/>:<Maximize2/>}{expanded?'退出全屏':'全屏'}
        </Button>
      </div>
    </div>
    <div className="repo-map-foot">
      <div className="repo-map-group">
        <Button variant="ghost" size="icon-sm" aria-label="缩小" onClick={()=>scale(grouped?.8:.625)}><Minus/></Button>
        <span>{(grouped?Math.round(zoom*100):frame.zoom).toLocaleString()}%</span>
        <Button variant="ghost" size="icon-sm" aria-label="放大" onClick={()=>scale(grouped?1.25:1.6)}><Plus/></Button>
        <Button variant="ghost" size="sm" aria-label="适配地图" onClick={()=>grouped?setBoardZoom(undefined):atlas.current?.fit()}><Focus/>适配</Button>
      </div>
    </div>
    {selection&&<AtlasEvidence readFile={readFile} key={revision} selection={selection} snapshot={snapshot} onOpen={onOpen}
      onArchitecture={openStack} onDismiss={close} onEnter={node=>{
        if(grouped&&node.repo){close();showGroups(false);atlas.current?.go(node.repo,'')}
        else atlas.current?.enter(node)
      }}/>}
    {hint&&<div className="repo-map-tip" style={{left:'clamp(6px, '+(hint.x+13)+'px, 100% - 272px)',top:'clamp(6px, '+(hint.y+13)+'px, 100% - 88px)'}}>
      <strong>{hint.label}</strong><small>{hint.description}</small>
    </div>}
  </div></>
}
