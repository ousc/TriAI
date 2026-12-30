import {Button as UiButton} from '../../components/ui/Button'
import { useMemo, useState, type PointerEvent } from 'react'
import type { Release } from '../../api/contracts'
import { navigate } from '../../navigation/routes'
import { CoverageDetail, type Coverage } from './CoverageDetail'
import { TextAlternative, Announcement } from '../../ui/accessibility/Reading'
import { composing } from '../../navigation/keyboard'
import { useRowWindow } from '../useRowWindow'

export type TimedEvent = {
  instance?:string
  run:string; clock:string; process:string; thread:string; id:string; name:string
  start:string; end:string; honey:string; coverage?:Coverage
}
type Interval = [bigint,bigint]
function percent(value:bigint, span:bigint) {
  return Number(value * 10000n / span)/100
}

// Timing can also be viewed before a trace has published evidence.
export function ClockGroup<T extends Omit<TimedEvent,'honey'|'coverage'>>({events,selected,select}: {
  events:T[]; selected?:T; select:(event:T)=>void
}) {
  const [first] = events
  const min = BigInt(first.start)
  const max = useMemo(()=>events.reduce((end,event) => BigInt(event.end) > end ? BigInt(event.end) : end,min+1n),[events,min])
  const [zoom,setZoom] = useState<Interval>()
  const [lo,hi] = zoom ?? [min,max]
  const span = hi-lo
  const [anchor,setAnchor] = useState<number>()
  const [edge,setEdge] = useState<number>()
  function fraction(e:PointerEvent<HTMLDivElement>) {
    const rect = e.currentTarget.getBoundingClientRect()
    return Math.round(10000*Math.max(0,Math.min(1,(e.clientX-rect.left)/Math.max(1,rect.width))))
  }
  function finish(e:PointerEvent<HTMLDivElement>) {
    if (anchor === undefined) return
    const end = fraction(e)
    const a = lo + span * BigInt(Math.min(anchor,end))/10000n
    const b = lo + span * BigInt(Math.max(anchor,end))/10000n
    if (b > a) setZoom([a,b])
    setAnchor(undefined)
    setEdge(undefined)
  }
  const ordered=useMemo(()=>{
    const lanes = new Map<string,T[]>()
    for (const event of events) {
      if (BigInt(event.end) < lo || BigInt(event.start) > hi) continue
      const key = JSON.stringify([event.instance,event.process,event.thread])
      const lane = lanes.get(key) ?? []
      lane.push(event)
      lanes.set(key,lane)
    }
    return [...lanes.values()].flat()
  },[events,lo,hi])
  const windowed=useRowWindow(ordered,56,lo+'-'+hi)
  return <div className="clock-group">
    <div className="workspace-line">
      <h3>批次 {first.run} · 时钟 {first.clock}</h3>
      <UiButton disabled={span < 2n} onClick={() => {
        const width = span / 2n
        const center = selected && events.includes(selected) ? BigInt(selected.start) : lo + span / 2n
        let start = center - width / 2n
        if (start < lo) start = lo
        if (start + width > hi) start = hi-width
        setZoom([start,start+width])
      }}>放大</UiButton>
      <UiButton disabled={!zoom} onClick={() => setZoom(undefined)}>恢复全段</UiButton>
    </div>
    <small>基准时间 · {String(min)} ns</small>
    <div className="time-ruler" onPointerDown={e => {
      e.currentTarget.setPointerCapture(e.pointerId)
      setAnchor(fraction(e));setEdge(fraction(e))
    }} onPointerMove={e => {if (anchor !== undefined) setEdge(fraction(e))}}
      onPointerUp={finish} onPointerCancel={() => {setAnchor(undefined);setEdge(undefined)}}>
      <span>+{String(lo-min)}</span><span>+{String(hi-min)} ns</span>
      {anchor !== undefined && edge !== undefined &&
        <i style={{left:Math.min(anchor,edge)/100+'%',width:Math.abs(edge-anchor)/100+'%'}}/>}
    </div>
    <div {...windowed.frame} aria-label="事件泳道"><div style={windowed.spacer}>
      {windowed.rows.map((event,index) => {
        const position=windowed.start+index
        const previous=windowed.rows[index-1]
        const left = Math.max(0,percent(BigInt(event.start)-lo,span))
        const right = Math.min(100,percent(BigInt(event.end)-lo,span))
        return <div key={event.id} data-read-row={position}>
          {(!previous || event.instance!==previous.instance || event.process!==previous.process || event.thread!==previous.thread) &&
            <small>{event.instance!==undefined&&<>实例 {event.instance} · </>}进程 {event.process} · 线程 {event.thread}</small>}
          <UiButton className="time-event" data-read-index={position} aria-pressed={selected === event}
          onKeyDown={e => {
            if (composing(e.nativeEvent) || (e.key !== 'ArrowDown' && e.key !== 'ArrowUp')) return
            const next=position+(e.key==='ArrowDown'?1:-1)
            e.preventDefault()
            if (ordered[next]) {windowed.focus(next,'.time-event');select(ordered[next])}
          }} onClick={() => select(event)}>
          <span>{event.name} · {event.id} · {String(BigInt(event.end)-BigInt(event.start))} ns</span>
          <span aria-hidden="true" className="time-track"><i style={{left:'min('+left+'%, calc(100% - 3px))',width:right-left+'%'}}/></span>
        </UiButton></div>
      })}
    </div></div>
  </div>
}

function TextRows({events,select,selected}:{events:readonly TimedEvent[];select:(event:TimedEvent)=>void;selected?:TimedEvent}) {
  const list=useRowWindow(events,56)
  return <div {...list.frame} aria-label="事件文本列表"><ol start={list.start+1} style={list.spacer}>
    {list.rows.map((event,index)=><li key={JSON.stringify([event.run,event.clock,event.id])}
      data-read-row={list.start+index} aria-posinset={list.start+index+1} aria-setsize={events.length}>
      <UiButton data-read-index={list.start+index} aria-pressed={selected===event} onClick={()=>select(event)}
        onKeyDown={e=>{
          if (composing(e.nativeEvent) || (e.key!=='ArrowUp' && e.key!=='ArrowDown')) return
          e.preventDefault()
          const next=list.start+index+(e.key==='ArrowDown'?1:-1)
          if(events[next]){list.focus(next,'');select(events[next])}
        }}>批次 {event.run} · {event.clock} · {event.instance!==undefined&&<>实例 {event.instance} · </>}进程 {event.process} · 线程 {event.thread} ·
        {event.name} · {event.id} · {event.start} 到 {event.end} ns</UiButton>
    </li>)}</ol></div>
}
export function EventTimeline({context,events}: {context:Release;events:readonly TimedEvent[]}) {
  return <Timeline key={JSON.stringify([context.workspace,context.release])} context={context} events={events}/>
}
function Timeline({context,events}: {context:Release;events:readonly TimedEvent[]}) {
  const [selected,select] = useState<TimedEvent>()
  const [revision,reset] = useState(0)
  const groups = useMemo(()=>{
    const map = new Map<string,TimedEvent[]>()
    for (const event of events) {
      const key = JSON.stringify([event.run,event.clock])
      const list = map.get(key) ?? []
      list.push(event)
      map.set(key,list)
    }
    for (const list of map.values()) list.sort((a,b)=>Number(BigInt(a.start)-BigInt(b.start)))
    return map
  },[events])
  if (!events.length) return null
  const coverage = selected?.coverage
  function endpoint(id:string) {
    return events.find(event => event.run === selected?.run && event.id === id &&
      event.coverage?.deployment === coverage?.deployment && event.coverage?.generation === coverage?.generation)
  }
  const verified = coverage && coverage.chain.kind !== 'unknown' &&
    (!endpoint(coverage.chain.send) || !endpoint(coverage.chain.write))
    ? {...coverage,chain:{kind:'unknown' as const}} : coverage
  return <div className="workspace-content">
    <h2>事件时间轴</h2>
    <TextAlternative label="按文本读取事件">
      <TextRows events={events} select={select} selected={selected}/>
    </TextAlternative>
    <Announcement text={selected ? '事件已选中 '+selected.id : '已载入 '+events.length+' 条事件'}/>
    {[...groups].map(([key,list]) => <ClockGroup key={key+revision}
      events={list}
      selected={selected} select={select}/>)}
    {selected && <div className="repository-row">
      <strong>选中事件 · {selected.name} · {selected.id}</strong>
      <UiButton onClick={() => navigate({page:'honey',context,selection:selected.honey})}>查看运行蜜</UiButton>
      {verified && <CoverageDetail report={verified} locate={id => {
        const match = endpoint(id)
        if (match) {select(match);reset(n=>n+1)}
      }}/>}
    </div>}
  </div>
}
