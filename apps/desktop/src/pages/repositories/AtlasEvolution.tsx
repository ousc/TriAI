import {workspaceBrowser} from '@/api/workspaceBrowser'
import {useEffect,useMemo,useRef,useState} from 'react'
import {ChevronDown,ChevronLeft,ChevronRight,GitFork,FileDiff} from 'lucide-react'
import {Collapsible} from 'radix-ui'
import {init,use} from 'echarts/core'
import {GraphChart,ScatterChart} from 'echarts/charts'
import {GridComponent,TooltipComponent} from 'echarts/components'
import {CanvasRenderer} from 'echarts/renderers'
import {Button} from '@/preview/ui/button'

use([GraphChart,ScatterChart,GridComponent,TooltipComponent,CanvasRenderer])

type Pin={name:string;branch:string;commit:string;url?:string}
type Props={pin:Pin;from?:string;to:string;onSelect:(sha:string)=>void}
type Revision={commit:string;parents:string[];children:string[];branches:string[];subject:string;time:number}
type Edge={from:string|null;to:string;files:unknown[];side:'from'|'to'}
type Data={nodes:Revision[];truncated:boolean}|{edges:Edge[]}
const oid=(id:unknown):id is string=>typeof id==='string'&&/^(?:[a-f0-9]{40}|[a-f0-9]{64})$/.test(id)
const short=(sha:string)=>sha.slice(0,8)
const tooltip={renderMode:'richText',confine:true,borderWidth:0,backgroundColor:'#253044',textStyle:{color:'#fff',fontSize:12}}

function parse(result:any,to:string,from?:string,graph=false):Data{
  if(graph){
    const nodes:Revision[]=result?.nodes
    if(!Array.isArray(nodes)||!nodes.some(node=>node.commit===to)||nodes.some(node=>
      !oid(node.commit)||!Array.isArray(node.parents)||!node.parents.every(oid)||
      !Array.isArray(node.children)||!node.children.every(oid)||!Array.isArray(node.branches)||
      !node.branches.every(b=>typeof b==='string')||!Number.isFinite(node.time)||typeof node.subject!=='string'
    ))throw Error('STALE')
    return {nodes,truncated:result.truncated===true}
  }
  const edges:Edge[]=result?.edges
  // Merge commits have multiple incoming edges. The server returns a
  // symmetric difference, not a linear list of consecutive revisions.
  if(!Array.isArray(edges)||result.to!==to||(from&&result.from!==from)||edges.some(edge=>
    (edge.from!==null&&!oid(edge.from))||!oid(edge.to)||!Array.isArray(edge.files)||!['from','to'].includes(edge.side)
  ))throw Error('STALE')
  return {edges}
}

function CommitChart({chart,height,width,labels,onSelect}:{
  chart:Record<string,unknown>;height:number;width:number;labels:string[];onSelect:Props['onSelect']
}){
  const ref=useRef<HTMLDivElement>(null)
  const select=useRef(onSelect)
  select.current=onSelect
  useEffect(()=>{
    const node=ref.current
    if(!node||!globalThis.ResizeObserver)return
    const plot=init(node)
    plot.on('click',event=>{
      const sha=labels[event.dataIndex]
      if(event.componentType==='series'&&event.dataType!=='edge'&&sha)select.current(sha)
    })
    plot.setOption(chart)
    const observer=new ResizeObserver(()=>plot.resize())
    observer.observe(node)
    return ()=>{observer.disconnect();plot.dispose()}
  },[chart,labels])
  return <div className="atlas-versions-scroll" style={{maxHeight:'39vh',overflowY:'auto'}}>
    <div ref={ref} role="img" aria-label="提交关系" style={{minWidth:width,height}}/>
  </div>
}

function Neighbors({nodes,truncated,to,from,onSelect}:Extract<Data,{nodes:Revision[]}>&Omit<Props,'pin'>){
  const graph=useMemo(()=>{
    const byId=new Map(nodes.map(row=>[row.commit,row]))
    const center=byId.get(to)!
    const levels=new Map([[to,0]])
    for(const key of ['parents','children'] as const){
      const sign=key==='parents'?-1:1
      for(const id of center[key])if(byId.has(id))levels.set(id,sign)
      for(const id of center[key])for(const next of byId.get(id)?.[key]??[]){
        if(byId.has(next)&&!levels.has(next))levels.set(next,2*sign)
      }
    }
    const groups=[-2,-1,0,1,2].map(level=>nodes.filter(n=>levels.get(n.commit)===level))
    const rows=Math.max(...groups.map(group=>group.length))
    const labels=groups.flat().map(n=>n.commit)
    const data=groups.flatMap((group,column)=>group.map((node,index)=>({
      id:node.commit,name:short(node.commit),value:[column,index-(group.length-1)/2],
      symbolSize:node.commit===to?14:10,
      itemStyle:{color:node.commit===to?'#316bcc':node.commit===from?'#ad731f':node.parents.length>1?'#8870be':'#719baf'},
    })))
    const links=groups.flat().flatMap(n=>n.parents.filter(parent=>levels.has(parent)).map(parent=>({
      source:parent,target:n.commit,lineStyle:{curveness:Math.abs(levels.get(parent)!-levels.get(n.commit)!)===1?0:0.22},
    })))
    const chart={
      animation:false,grid:{top:4,bottom:24,left:42,right:42},
      xAxis:{type:'value',min:0,max:4,show:false},yAxis:{type:'value',min:-rows/2,max:rows/2,show:false},
      tooltip:{...tooltip,formatter:({dataIndex,dataType}:{dataIndex:number;dataType:string})=>{
        if(dataType==='edge')return ''
        const n=byId.get(labels[dataIndex])!
        return [n.branches.join(' · '),n.subject.slice(0,80),new Date(n.time).toLocaleString()].filter(Boolean).join('\n')
      }},
      series:[{type:'graph',coordinateSystem:'cartesian2d',layout:'none',data,links,
        edgeSymbol:['none','arrow'],edgeSymbolSize:6,lineStyle:{width:1.5,color:'#7792b0'},
        label:{show:true,position:'bottom',fontFamily:'monospace',fontSize:11,color:'#566784'},
        emphasis:{focus:'adjacency'},
      }],
    }
    return {chart,labels,center,height:Math.max(90,rows*46+32)}
  },[nodes,to,from])
  return <>
    <CommitChart {...graph} width={475} onSelect={onSelect}/>
    <div className="atlas-revisions">
      {graph.center.parents.map(sha=><Button key={sha} variant="ghost" size="sm" title={sha}
        onClick={()=>onSelect(sha)}><ChevronLeft/>父提交 {short(sha)}</Button>)}
      {graph.center.children.map(sha=><Button key={sha} variant="ghost" size="sm" title={sha}
        onClick={()=>onSelect(sha)}>子提交 {short(sha)}<ChevronRight/></Button>)}
      {truncated&&<small>仅显示部分相邻提交</small>}
    </div>
  </>
}

function FileCounts({edges,onSelect}:Extract<Data,{edges:Edge[]}>&Pick<Props,'onSelect'>){
  const [first,page]=useState(0)
  const size=40
  const {chart,labels}=useMemo(()=>{
    const visible=edges.slice(first,first+size)
    const labels=visible.map(edge=>edge.to)
    const chart={
      animation:false,grid:{left:44,right:16,top:16,bottom:28},
      xAxis:{type:'category',data:labels.map(short),axisLabel:{color:'#617184',fontSize:11}},
      yAxis:{type:'value',minInterval:1,axisLabel:{fontSize:10},splitLine:{lineStyle:{color:'#8da2be22'}}},
      tooltip:{...tooltip,formatter:({dataIndex}:{dataIndex:number})=>{
        const edge=visible[dataIndex]
        return (edge.from?short(edge.from):'首次提交')+' → '+short(edge.to)+'\n'+edge.files.length+' 个文件'
      }},
      series:[{type:'scatter',symbolSize:12,data:visible.map((edge,i)=>({
        value:[i,edge.files.length],symbol:edge.side==='from'?'diamond':'circle',
        itemStyle:{color:edge.side==='from'?'#ad731f':'#316bcc'},
      }))}],
    }
    return {chart,labels}
  },[first,edges])
  if(!edges.length)return <small>没有文件变化</small>
  return <>
    <div className="atlas-revisions">
      <span>变更文件数 · {first+1}–{first+labels.length} / {edges.length}</span>
      {edges.length>size&&<>
        <Button variant="ghost" size="icon-sm" aria-label="前一组变更" disabled={!first} onClick={()=>page(first-size)}><ChevronLeft/></Button>
        <Button variant="ghost" size="icon-sm" aria-label="后一组变更" disabled={first+size>=edges.length} onClick={()=>page(first+size)}><ChevronRight/></Button>
      </>}
    </div>
    <CommitChart chart={chart} labels={labels} width={Math.max(295,labels.length*23)} height={146} onSelect={onSelect}/>
  </>
}

function Panel({op,pin,from,to,onSelect}:Props&{op:'graph'|'evolution'}){
  const [attempt,retry]=useState(0)
  const [data,set]=useState<Data>()
  const [failed,fail]=useState(false)
  const {name,url,branch,commit}=pin
  useEffect(()=>{
    const request=new AbortController()
    fail(false)
    void fetch('/__triai/history',{method:'POST',credentials:'same-origin',redirect:'error',
      cache:'no-store',signal:request.signal,headers:{'Content-Type':'application/json','x-triai-dev':'1'},
      body:JSON.stringify({name,url,branch,commit,from,to,op})})
      .then(async response=>{
        if(!response.ok)throw Error()
        const {result}=await response.json()
        if(!request.signal.aborted)set(parse(result,to,from,op==='graph'))
      }).catch(()=>{if(!request.signal.aborted)fail(true)})
    return ()=>request.abort()
  },[name,url,branch,commit,from,to,op,attempt])
  if(failed)return <div role="alert">读不到这段历史 <Button variant="ghost" size="sm" onClick={()=>retry(n=>n+1)}>重试</Button></div>
  if(!data)return <small role="status">读取中…</small>
  return 'nodes' in data?<Neighbors {...data} to={to} from={from} onSelect={onSelect}/>:<FileCounts {...data} onSelect={onSelect}/>
}

export function AtlasEvolution({pin,from,to,onSelect}:Props){
  const [opened,open]=useState<'graph'|'evolution'>()
  if(!workspaceBrowser||!oid(to))return null
  return <div className="min-w-0">
    {(['graph','evolution'] as const).map(op=>{
      const Icon=op==='graph'?GitFork:FileDiff
      const base=op==='graph'?undefined:from
      return <Collapsible.Root key={op} open={opened===op} onOpenChange={value=>open(value?op:undefined)}>
        <Collapsible.Trigger asChild>
          <Button size="sm" variant="ghost" className="atlas-diff-toggle">
            <ChevronDown/><Icon/>{op==='graph'?'提交关系':'文件演进'}
          </Button>
        </Collapsible.Trigger>
        <Collapsible.Content>
          {opened===op&&<Panel key={JSON.stringify([pin.name,pin.url,pin.branch,pin.commit,base,to])}
            op={op} pin={pin} from={base} to={to} onSelect={onSelect}/>}
        </Collapsible.Content>
      </Collapsible.Root>
    })}
  </div>
}
