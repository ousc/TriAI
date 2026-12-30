import {useCallback,useState,useMemo,useSyncExternalStore,type ReactNode} from 'react'
import {Activity,CalendarDays,Server} from 'lucide-react'
import Metric from '@/components/kokonutui/metric-card'
import Terrain from '@/components/kokonutui/activity-terrain'
import Grid,{type WidgetGridItem,type WidgetLayoutItem} from '@/components/kokonutui/bento-grid'
import {activityOf} from '../../api/activity'

export type Store=NonNullable<ReturnType<typeof activityOf>>
const empty:ReturnType<Store['read']>=[]
const read=()=>empty
const subscribe=()=>()=>{}
function date(time:number){
  const d=new Date(time)
  return new Date(time-d.getTimezoneOffset()*60000).toISOString().slice(0,10)
}
export function Stats({store,release,children}:{store?:Store;release?:string;children?:ReactNode}){
  const [height,resize]=useState(460)
  const [layout]=useState(()=>{
    try {
      const saved=JSON.parse(localStorage.getItem('triai.stats.layout')||'null') as WidgetLayoutItem[]
      if(saved?.length===3 && ['queries','status','terrain'].every(id=>saved.some(x=>x.id===id&&Number.isInteger(x.span)&&x.span>=2&&x.span<=6)))return saved
    }catch{ /* local preferences unavailable */ }
  })
  const measure=useCallback((element:HTMLDivElement|null)=>{
    const card=element?.firstElementChild
    if(!card||!globalThis.ResizeObserver)return
    const update=()=>resize(Math.max(376,card.clientHeight+70))
    const observer=new ResizeObserver(update)
    observer.observe(card)
    update()
    return ()=>observer.disconnect()
  },[])
  const rows=useSyncExternalStore(store?.subscribe??subscribe,store?.read??read)
  const end=date(Date.now())
  const items=useMemo<WidgetGridItem[]>(()=>{
    const events=rows.filter(row=>row.release===release&&row.client!=='cursor')
    const day=new Date(end).valueOf()
    const data=Array.from({length:364},(_,i)=>({date:new Date(day-(363-i)*86400000).toISOString().slice(0,10),parts:[0,0,0]}))
    const dates=new Map(data.map(d=>[d.date,d.parts]))
    // The plotted population is the current session's retained activity, not
    // a service uptime history. Never infer healthy days from missing events.
    for(const row of events){
      const parts=dates.get(date(row.at))
      if(parts)parts[row.op==='calls'||row.op==='trace'?0:row.op==='search'||row.op==='references'?1:2]++
    }
    const counts=data.map(d=>d.parts.reduce((a,b)=>a+b))
    return [
      {id:'queries',title:'查询分布',icon:<Activity/>,defaultSpan:3,render:()=> <div ref={measure} data-no-press className="widget query-widget">
        <Metric label="当前会话 · 最近 48 条" format="number" locale="zh-CN" data={data}
          segments={['调用链','检索与引用','其他查询']} events={[]}/></div>},
      {id:'status',title:'索引状态',icon:<Server/>,defaultSpan:3,render:()=> <div data-no-press className="widget status-widget">{children}</div>},
      {id:'terrain',title:'活跃度',icon:<CalendarDays/>,defaultSpan:6,render:()=> <div data-no-press className="widget terrain">
        <Terrain title="当前会话 · 每日查询" data={counts} endDate={end} defaultFlat/></div>},
    ]
  },[rows,end,release,children,measure])
  return <div className="dashboard-stats"><h1>使用统计</h1><Grid className="stats" items={items} rowHeight={height} defaultLayout={layout}
    onLayoutChange={value=>{try{localStorage.setItem('triai.stats.layout',JSON.stringify(value))}catch{/* ephemeral */}}}/></div>
}
