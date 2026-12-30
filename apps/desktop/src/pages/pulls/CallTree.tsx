import {useEffect,useMemo,useRef,useState} from 'react'
import Tree,{type DataNode} from '@rc-component/tree'
import {Tabs} from 'radix-ui'
import {ArrowLeft,ChevronRight,CornerDownRight,FileCode2,Waypoints} from 'lucide-react'
import {Button as B} from '@/preview/ui/button'
import {Select,SelectContent,SelectItem,SelectTrigger,SelectValue} from '@/preview/ui/select'
import AICitations from '../../components/kokonutui/ai-citations'
import {navigate} from '../../navigation/routes'
import type {Connections,Edge} from './associations'
import '@rc-component/tree/assets/index.css'

type Index=Map<string, Map<string,Edge[]>>
type Paths={incoming:Index;outgoing:Index;roots:Set<string>}
function add(index:Index,from:string,to:string,edge:Edge){
  if(!index.has(from))index.set(from,new Map())
  const items=index.get(from)!
  if(!items.has(to))items.set(to,[])
  const evidence=items.get(to)!
  if(!evidence.some(x=>x.site===edge.site&&x.honey===edge.honey))evidence.push(edge)
}

function paths(edges:Edge[]){
  const targets=new Map<string,Paths>()
  for(const edge of edges){
    const layer=/^(静态)?(上游|下游)(?: · (.+))?$/.exec(edge.layer)
    if(!layer||edge.depth<1)continue
    // Static links and different build targets each have their own traversal.
    const target=layer[1]?'静态分析':'构建 · '+layer[3]
    if(!targets.has(target))targets.set(target,{incoming:new Map(),outgoing:new Map(),roots:new Set()})
    const graph=targets.get(target)!
    add(graph.outgoing,edge.from,edge.to,edge)
    add(graph.incoming,edge.to,edge.from,edge)
    if(edge.depth===1)graph.roots.add(layer[2]==='上游'?edge.to:edge.from)
  }
  return Array.from(targets).filter(([,g])=>g.roots.size)
}
export function CallTree({report}:{report:Connections}){
  const choices=useMemo(()=>paths(report.edges),[report])
  const [selected,select]=useState('')
  const [target,graph]=choices.find(([title])=>title===selected)??choices[0]??[]
  const [root,start]=useState('')
  if(!graph)return null
  const roots=[...graph.roots]
  const focus=graph.roots.has(root)?root:roots[0]
  return <div className="rq-calls">
    <div className="pr-bar">
      <h2><Waypoints/>调用关系 <small>{report.pin.ref.slice(0,7)}</small></h2>
      {choices.length===1?<small>{target}</small>:<Select value={target} onValueChange={select}>
        <SelectTrigger aria-label="构建目标"><SelectValue/></SelectTrigger>
        <SelectContent>{choices.map(([title])=><SelectItem key={title} value={title}>{title}</SelectItem>)}</SelectContent>
      </Select>}
      {roots.length>1&&<Select value={focus} onValueChange={start}>
        <SelectTrigger aria-label="变更符号"><SelectValue/></SelectTrigger>
        <SelectContent>{roots.map(id=><SelectItem value={id} key={id}>{report.labels.get(id)||id}</SelectItem>)}</SelectContent>
      </Select>}
    </div>
    <Branches key={JSON.stringify([target,focus])} graph={graph} root={focus} report={report}/>
  </div>
}

function Branches({graph,root,report}:{graph:Paths;root:string;report:Connections}){
  const [history,save]=useState([root])
  const focus=history.at(-1)!
  const [dir,set]=useState(graph.outgoing.has(root)?'out':'in')
  const [picked,pick]=useState([root])
  const [open,expand]=useState([JSON.stringify([root])])
  const tree=useRef<Tree>(null)
  const [show,more]=useState(false)
  const selected=JSON.stringify(picked)
  useEffect(()=>{
    const frame=requestAnimationFrame(()=>tree.current?.scrollTo({key:selected,align:'auto'}))
    return()=>cancelAnimationFrame(frame)
  },[selected])
  const index=dir==='in'?graph.incoming:graph.outgoing
  const neighbors=(id:string)=>[...index.get(id)?.keys()??[]]
  const label=(id:string)=>report.labels.get(id)||id
  const anchor=(id:string)=>report.anchors.find(a=>a.id===id)
  const context={workspace:report.pin.workspace,release:report.pin.release}
  const source=(id:string)=>navigate({page:'knowledge',context,selection:id})
  const expanded=new Set(open)
  function build(xs:string[]):DataNode{
    const id=xs.at(-1)!,loop=xs.slice(0,-1).includes(id),key=JSON.stringify(xs)
    const next=loop?[]:neighbors(id),site=anchor(id)
    return {key,title:<span className="treeTitle"><bdi title={id}>{label(id)}</bdi>
      <small>{loop?'递归':site&&site.file+' · '+site.line}</small></span>,
      isLeaf:!next.length,children:expanded.has(key)?next.map(n=>build([...xs,n])):undefined}
  }
  const name=picked.at(-1)!,parent=picked.at(-2),location=anchor(name)
  const evidence=parent?index.get(parent)?.get(name):undefined
  function reset(x:string){pick([x]);expand([JSON.stringify([x])]);more(false)}
  function jump(x:string){if(x!==focus)save([...history,x]);reset(x)}
  function follow(){
    const xs=[...picked],seen=new Set(xs),keys=new Set(open)
    while(true){
      keys.add(JSON.stringify(xs))
      const next=neighbors(xs.at(-1)!)[0]
      if(!next||seen.has(next))break
      seen.add(next);xs.push(next)
    }
    expand([...keys]);pick(xs)
  }
  return <div className="callView">
    <div className="strip">
      <B variant="ghost" size="icon" aria-label="返回上个起点" disabled={history.length<2} onClick={()=>{reset(history.at(-2)!);save(history.slice(0,-1))}}><ArrowLeft/></B>
      <Tabs.Root value={dir} onValueChange={d=>{set(d);reset(focus)}}><Tabs.List aria-label="调用方向"><Tabs.Trigger value="in">调用方</Tabs.Trigger><Tabs.Trigger value="out">被调用方</Tabs.Trigger></Tabs.List></Tabs.Root>
      <div className="grow"/><B size="sm" variant="ghost" onClick={follow}>追到末端</B><B variant="ghost" size="sm" onClick={()=>reset(focus)}>收起</B>
    </div>
    <div className="path">{picked.length>4&&!show&&<B size="sm" variant="ghost" onClick={()=>more(true)}>前 {picked.length-3} 层</B>}
      {picked.map((x,i)=>picked.length>4&&!show&&i<picked.length-3?null:<B key={i} size="sm" variant="ghost" onClick={()=>pick(picked.slice(0,i+1))}>{i>0&&<ChevronRight/>}{label(x)}</B>)}
      {show&&<B size="sm" variant="ghost" onClick={()=>more(false)}>收起路径</B>}
    </div>
    <div className="branches">
      <div className="treeBox"><Tree ref={tree} height={270} itemHeight={32} virtual showIcon={false}
        switcherIcon={p=>p.isLeaf?null:<ChevronRight size={14}/>} selectedKeys={[selected]} expandedKeys={open}
        onExpand={(keys,info)=>{expand(keys.map(String));const xs=JSON.parse(String(info.node.key)) as string[]
          if(!info.expanded&&xs.every((x,i)=>x===picked[i]))pick(xs)}}
        onSelect={(_,info)=>pick(JSON.parse(String(info.node.key)))} treeData={[build([focus])]}/></div>
      <div className="symbols">
        <small>{picked.length-1} 跳</small><strong>{label(name)}</strong>
        <B variant="ghost" onClick={()=>source(name)}><FileCode2/>{location?location.file+':'+location.line:'查看符号'}</B>
        <B disabled={name===focus} variant="secondary" onClick={()=>jump(name)}><CornerDownRight/>设为起点</B>
        {evidence?.map((edge,i)=><div className="pr-link-row" key={i}>
          {edge.site&&<B variant="ghost" onClick={()=>source(edge.site!)}>调用点</B>}
          {edge.honey&&<AICitations source={{...context,honey_id:edge.honey,title:label(edge.from)+' → '+label(edge.to)}}
            onOpen={({honey_id})=>navigate({page:'honey',context,selection:honey_id})}/>}
        </div>)}
      </div>
    </div>
  </div>
}
