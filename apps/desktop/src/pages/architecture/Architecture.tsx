import {useEffect,useMemo,useRef,useState} from 'react'
import {Button} from '@/preview/ui/button'
import {Select} from '../../components/ui/Select'
import {ArrowLeft,ArrowRight,Eye,Focus,Minus,Plus,RotateCcw} from 'lucide-react'
import {Diagram,type Pick} from './Diagram'
import {NeighborhoodMap} from './NeighborhoodMap'
import {Inspector} from './Inspector'
import {views,project,initial,indexSnapshot,label,type Filters,type Snapshot,type View} from './model'
import {layout,slices} from './layout'
import './architecture.css'

const text:Record<View,string>={
  overview:'仓库间的直接关系，层级仅来自选定配置的依赖分区',
  dependencies:'使用方指向提供方，未将间接可达性当成直接依赖',
  components:'按组件类别分组，同组成员并列展示',
  capabilities:'能力来自入口、行为与结果记录',
  products:'构建声明、静态步骤和交付观察按证据分别展示',
  specification:'条款、实现与偏差按各自条件核对',
  runtime:'静态接口及数据依赖不代表实际运行',
  impact:'选择提供方仓库查看其直接使用方，仅展示潜在影响，不判定实际回归',
}
function Options({label:aria,value,items,set}:{label:string;value:string;items:string[][];set:(value:string)=>void}){
  return <Select aria-label={aria} value={value} onValueChange={set}>
    {items.map(([id,text])=><Select.Option key={id} value={id}>{text}</Select.Option>)}
  </Select>
}
function changeSet(prev:Set<string>,id:string){
  const result=new Set(prev)
  if(!result.delete(id))result.add(id)
  return result
}
export function Architecture({snapshot:s,first='overview'}:{snapshot:Snapshot;first?:View}){
  const [filters,update]=useState<Filters>(()=>initial(first))
  const [selection,select]=useState<Pick>()
  const [page,seek]=useState(0)
  const [zoom,setZoom]=useState(1)
  const [width,measure]=useState(0)
  const [roster,setRoster]=useState(false)
  const [search,find]=useState('')
  const frame=useRef<HTMLDivElement>(null)
  const index=useMemo(()=>indexSnapshot(s),[s])
  const options=useMemo(()=>{
    const kinds=new Set<string>(),conditions=new Set<string>()
    for(const collection of [s.facts,s.edges])for(const f of collection){
      kinds.add(f.kind)
      if(f.condition)conditions.add(f.condition)
    }
    return {kinds:[...kinds].sort(),conditions:[...conditions].sort()}
  },[s])
  const graph=useMemo(()=>project(index,filters),[index,filters])
  const compact=filters.view==='overview'&&graph.nodes.length>8&&graph.edges.length>0
  const pages=useMemo(()=>slices(graph,compact),[graph,compact])
  const drawing=useMemo(()=>layout(pages[page]),[pages,page])
  useEffect(()=>{
    const element=frame.current!
    const resize=()=>measure(element.clientWidth)
    resize()
    if(typeof ResizeObserver==='undefined')return
    const observer=new ResizeObserver(resize)
    observer.observe(element)
    return ()=>observer.disconnect()
  },[])
  const reset=(next:Partial<Filters>)=>{
    select(undefined);seek(0);update(f=>({...f,focus:'',...next}))
    if(frame.current){frame.current.scrollLeft=0;frame.current.scrollTop=0}
  }
  const view=filters.view
  const picked=selection&&('node' in selection?selection.node.id:selection.bundle.id)
  const changeView=(next:View,repo='')=>{reset({...initial(next),repo,hidden:filters.hidden});setZoom(1)}
  const state=filters.weak?'含待核验':'默认范围'
  const displayed=pages[page].bundles.reduce((n,b)=>n+b.relations.length,0)
  const witnesses=useMemo(()=>{
    const spans=new Set<string>()
    for(const b of pages[page].bundles)for(const i of b.supports)for(const e of s.facts[i].evidence)
      spans.add(JSON.stringify([e.file.repo,e.file.commit,e.file.path,e.file.config,e.start,e.end]))
    return spans.size
  },[s,pages,page])
  const description=[s.release.slice(0,12),state,pages[page].nodes.length+' 个节点',displayed+' 组关系',witnesses+' 处证据',
    !displayed&&graph.weak&&!filters.weak?'另有 '+graph.weak+' 项待核验等记录':'',
    pages.length>1?(page+1)+' / '+pages.length:''].filter(Boolean).join('   ·   ')
  const documentWidth=compact?1392:drawing.width
  const fit=Math.max(compact?.84:.64,Math.min(1,(width||documentWidth)/documentWidth))*zoom
  const conditions=search?options.conditions.filter(c=>c.toLowerCase().includes(search.toLowerCase())):options.conditions
  const matches=conditions.slice(0,80)
  if(filters.condition&&!matches.includes(filters.condition))matches.unshift(filters.condition)
  const heading=views[view]
  const hiddenRecords=useMemo(()=>s.edges.reduce((n,e)=>n+(e.hidden??0),0),[s])
  const filtered=!!filters.condition||!!filters.kind||!!filters.repo||!!filters.hidden.size||!!filters.focus
  return <div className="ar-view" data-view={view}>
    <div className="ar-toolbar">
      <Options label="架构视图" value={view} items={Object.entries(views)} set={v=>changeView(v as View)}/>
      <Options label="仓库" value={filters.repo} items={[['','全部仓库'],...s.repositories.filter(p=>!filters.hidden.has(p.repo)).map(p=>[p.repo,p.repo])]} set={repo=>reset({repo})}/>
      <Options label="关系类型" value={filters.kind} items={[['','全部关系'],...options.kinds.map(k=>[k,label(k)])]} set={kind=>reset({kind})}/>
      {options.conditions.length>80&&<input aria-label="查找条件" placeholder="查找条件" value={search} onChange={e=>find(e.target.value)}/>}
      {!!options.conditions.length&&<Options label="适用条件" value={filters.condition} items={[['','全部条件'],...matches.map(k=>[k,k])]} set={condition=>reset({condition})}/>}
      <Button variant="outline" aria-pressed={filters.weak} onClick={()=>reset({weak:!filters.weak})}>待核验与其他状态 · {graph.weak}</Button>
      <Button variant="ghost" aria-expanded={roster} onClick={()=>setRoster(!roster)}><Eye/>仓库显隐 {filters.hidden.size||''}</Button>
      <Button variant="ghost" aria-label="重置架构视图" title="重置架构视图" onClick={()=>{reset(initial(view));setZoom(1);find('');setRoster(false)}}><RotateCcw/></Button>
    </div>
    {roster&&<div className="ar-roster">
      {s.repositories.map(p=><Button key={p.repo} variant="outline" aria-pressed={!filters.hidden.has(p.repo)}
        title={p.commit+' · '+p.config} onClick={()=>reset({hidden:changeSet(filters.hidden,p.repo),repo:filters.repo===p.repo?'':filters.repo})}>{p.repo}</Button>)}
      <Button variant="ghost" onClick={()=>reset({hidden:new Set()})}>恢复全部</Button>
    </div>}
    <div className="ar-note">
      <span>{text[view]}。
        {(view==='overview'||view==='dependencies')&&index.basis&&<span title={index.basis.condition}> 分层依据为{label(index.basis.kind)}{index.basis.condition&&'（'+index.basis.condition.slice(0,48)+(index.basis.condition.length>48?'…':'')+'）'}。</span>}{filtered&&(view==='overview'||view==='dependencies')&&' 筛选保留原始层级。'}{filters.condition&&' 当前条件 '+filters.condition}
        {options.conditions.length>80&&conditions.length>80&&' 条件菜单展示前 80 项，可搜索缩小范围。'}</span>
      <div className="ar-row">
        {filters.focus&&<Button variant="outline" onClick={()=>reset({})}><Focus/>取消聚焦</Button>}
        {!!filters.expanded.size&&<Button variant="ghost" onClick={()=>reset({expanded:new Set()})}>收起分组</Button>}
        <Button variant="ghost" aria-label="缩小" disabled={zoom<=.25} onClick={()=>setZoom(z=>z-.25)}><Minus/></Button>
        <Button variant="ghost" aria-label="恢复图幅" onClick={()=>setZoom(1)}>{Math.round(fit*100)}%</Button>
        <Button variant="ghost" aria-label="放大" disabled={zoom>=3} onClick={()=>setZoom(z=>z+.25)}><Plus/></Button>
      </div>
    </div>
    <div className="ar-body">
      <div className="ar-frame" ref={frame} tabIndex={0} aria-label="架构图画布">
        <div style={{width:Math.round(documentWidth*fit),margin:'auto'}}>
          {compact?<NeighborhoodMap slice={pages[page]} title={heading} description={description} setPick={select} highlight={picked}/>:
          <Diagram drawing={drawing} title={heading} description={description} setPick={select} highlight={picked} roots={graph.roots} overview={view==='overview'||view==='dependencies'}/>}
        </div>
        {!graph.edges.length&&!!graph.weak&&!filters.weak&&<Button variant="outline" onClick={()=>reset({weak:true})}>展开待核验与其他状态</Button>}
      </div>
      {selection&&<Inspector key={picked} pick={selection} index={index} nodes={pages[page].nodes} close={()=>select(undefined)}
        hide={r=>reset({hidden:changeSet(filters.hidden,r),repo:filters.repo===r?'':filters.repo})} expand={id=>reset({expanded:changeSet(filters.expanded,id)})}
        focus={id=>reset({focus:id})} components={repo=>changeView('components',repo)}/>}
    </div>
    <div className="ar-note">
      <span title={s.release}>{s.repositories.length} 个仓库 · 快照收录 {s.facts.length.toLocaleString()}{s.total_facts!=null?' / '+s.total_facts.toLocaleString():''} 项事实
        {hiddenRecords>0?' · 精简快照另省略 '+hiddenRecords.toLocaleString()+' 项支持':''}
        {' · '}当前显示 {pages[page].nodes.length}/{graph.nodes.length} 个节点、{displayed}/{graph.edges.length} 组关系
        {!!graph.hidden&&' · 另有 '+graph.hidden+' 项被筛选或折叠'}
      </span>
      {pages.length>1&&<div className="ar-row">
        <Button variant="ghost" disabled={page===0} aria-label="上一组关系" onClick={()=>{select(undefined);seek(page-1)}}><ArrowLeft/></Button>
        {page+1} / {pages.length}
        <Button variant="ghost" disabled={page===pages.length-1} aria-label="下一组关系" onClick={()=>{select(undefined);seek(page+1)}}><ArrowRight/></Button>
      </div>}
    </div>
  </div>
}
