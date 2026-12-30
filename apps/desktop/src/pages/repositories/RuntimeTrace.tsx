import {useEffect,useRef,useState} from 'react'
import {Play,Square,ZoomIn,ZoomOut,FileCode2} from 'lucide-react'
import {Timeline} from 'vis-timeline/standalone'
import 'vis-timeline/styles/vis-timeline-graph2d.min.css'
import {Button as B} from '@/preview/ui/button'
import type {RuntimeEvent} from './AtlasRuntime'
import './runtime-trace.css'

function duration(ns:bigint){
  if(ns<1000n)return ns+' ns'
  const divisor=ns<1_000_000n?1000n:ns<1_000_000_000n?1_000_000n:1_000_000_000n
  const fraction=(ns%divisor).toString().padStart(divisor.toString().length-1,'0').replace(/0+$/,'')
  return String(ns/divisor)+(fraction?'.'+fraction:'')+(divisor===1000n?' µs':divisor===1_000_000n?' ms':' s')
}

// vis accepts HTML strings. Only DOM text nodes carry imported values.
function text(value:string){
  const node=document.createElement('span')
  node.textContent=value
  return node
}
const groupLabel=(event:RuntimeEvent)=>[event.instance,event.process,event.thread].filter(v=>v&&v!=='—').join(' · ')||'进程'

export default function RuntimeTrace({events,visit}:{events:RuntimeEvent[];visit:(path:string,line:number)=>void}){
  const holder=useRef<HTMLDivElement>(null)
  const timeline=useRef<Timeline|null>(null)
  const [index,pick]=useState(0)
  const [playing,play]=useState(false)
  const origin=BigInt(events[0].start)
  const elapsed=events.reduce((max,event)=>BigInt(event.end)>max?BigInt(event.end):max,origin)-origin
  const selected=events[index]
  const target=selected.location
  // Preserve sub-ms timing on an integer axis; only the display is scaled.
  let unit=1n
  while(elapsed/unit>10_000_000n)unit*=1000n
  const extent=Math.max(10,Number((elapsed+unit-1n)/unit))
  useEffect(()=>{
    if(!holder.current)return
    const groups=new Map<string,{id:number;content:HTMLElement}>()
    const items=events.map((event,id)=>{
      const key=JSON.stringify([event.instance,event.process,event.thread])
      const row=groups.get(key)??{id:groups.size,content:text(groupLabel(event))}
      groups.set(key,row)
      const start=Number((BigInt(event.start)-origin)/unit)
      const end=Number((BigInt(event.end)-origin+unit-1n)/unit)
      return {id,group:row.id,content:'',start:new Date(start),end:new Date(Math.max(start+1,end))}
    })
    const view=new Timeline(holder.current,items,[...groups.values()],{
      autoResize:true,minHeight:177,maxHeight:410,verticalScroll:true,
      start:0,end:extent,min:0,max:extent,zoomMin:Math.min(8,extent),zoomMax:extent,
      showCurrentTime:false,showMajorLabels:false,showTooltips:false,stack:true,orientation:'top',margin:{item:8},
      format:{minorLabels:date=>duration(BigInt(Math.max(0,date.valueOf()))*unit)},
      template:item=>text(events[item?.id]?.name??''),
    })
    timeline.current=view
    view.setSelection([0])
    view.on('select',e=>{
      const id=e.items[0]
      if(Number.isSafeInteger(id)&&events[id]){play(false);pick(id)}
    })
    return ()=>{timeline.current=null;view.destroy()}
  },[events,extent,origin,unit])
  useEffect(()=>{
    const view=timeline.current
    if(!playing||!view)return
    view.setWindow(0,extent,{animation:false})
    const begin=performance.now()
    let frame=0,previous=-1
    function step(now:number){
      const progress=Math.min(1,Math.max(0,(now-begin)/5000))
      const current=origin+elapsed*BigInt(Math.round(progress*1_000_000))/1_000_000n
      let next=previous
      while(next+1<events.length&&BigInt(events[next+1].start)<=current)next++
      if(previous!==next){previous=next;pick(next);view?.setSelection([next])}
      if(progress<1)frame=requestAnimationFrame(step)
      else play(false)
    }
    frame=requestAnimationFrame(step)
    return ()=>cancelAnimationFrame(frame)
  },[events,playing,extent,elapsed,origin])
  return <>
    <div className="strip">
      <small title={selected.run}>Trace {selected.run.slice(0,8)} · {duration(elapsed)}</small>
      <div className="grow"/>
      <B size="icon" variant="ghost" aria-label="缩小" onClick={()=>timeline.current?.zoomOut(.6)}><ZoomOut/></B>
      <B size="icon" variant="ghost" aria-label="放大" onClick={()=>timeline.current?.zoomIn(.55)}><ZoomIn/></B>
      {events.length>1&&elapsed>0n&&<B size="sm" variant="ghost" onClick={()=>play(!playing)}>
        {playing?<><Square/>停止</>:<><Play/>播放</>}
      </B>}
    </div>
    <div ref={holder} className="runtime"/>
    <div className="evidence">
      {groupLabel(selected)}　<strong>{selected.name}</strong>　{duration(BigInt(selected.start)-origin)} – {duration(BigInt(selected.end)-origin)}　·　{duration(BigInt(selected.end)-BigInt(selected.start))}
      {target&&<B size="sm" variant="ghost" onClick={()=>visit(target.path,target.line)}><FileCode2/>{target.path}:{target.line}</B>}
    </div>
  </>
}
