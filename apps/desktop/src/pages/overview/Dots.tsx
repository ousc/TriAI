import {useEffect,useRef} from 'react'
import {ChevronRight,HardDrive} from 'lucide-react'
import {init,use} from 'echarts/core'
import {ScatterChart} from 'echarts/charts'
import {GridComponent,TooltipComponent} from 'echarts/components'
import {CanvasRenderer} from 'echarts/renderers'
import {Button} from '@/preview/ui/button'
import {labels,filters,type Filter,type Row} from './useCatalog'

use([ScatterChart,GridComponent,TooltipComponent,CanvasRenderer])
const hidden={type:'value',show:false,min:0}
export function Dots({repos,detail,view}:{repos:Row[];detail:(row:Row)=>void;view:(filter:Filter)=>void}){
  const el=useRef<HTMLDivElement>(null)
  const click=useRef(detail)
  click.current=detail
  const n=repos.length,ok=repos.filter(x=>x.rev).length
  useEffect(()=>{
    const host=el.current
    if(!host||!n||!globalThis.ResizeObserver)return
    const chart=init(host)
    const cols=Math.ceil(n/(n>400?15:5))
    chart.on('click',a=>{const row=repos[a.dataIndex];if(row)click.current(row)})
    const observer=new ResizeObserver(()=>chart.resize())
    observer.observe(host)
    chart.setOption({
      animation:false,grid:{left:7,right:7,top:8,bottom:8},
      tooltip:{renderMode:'richText',confine:true,borderWidth:0,backgroundColor:'#253044',textStyle:{color:'#fff',fontSize:12},
        formatter:({data}:{data:{tip:string}})=>data.tip},
      xAxis:{...hidden,max:cols-1||1},yAxis:{...hidden,inverse:true,max:n>400?14:4},
      series:[{type:'scatter',symbolSize:n>400?3.6:8,emphasis:{scale:1.5},
        data:repos.map((x,i)=>({
          value:[i%cols,Math.floor(i/cols)],
          tip:[x.name,x.branch,x.rev.slice(0,7)||'未发布',x.reason||labels[x.s+1]].filter(Boolean).join(' · '),
          itemStyle:{color:!x.rev?'#cdd3df':['#64b9a1','#efa53e','#db7060'][x.s]},
        }))}],
    })
    return ()=>{observer.disconnect();chart.dispose()}
  },[repos,n])
  return <section className="plot dots">
    <h2><HardDrive/>可查询仓库<Button variant="ghost" size="sm" onClick={()=>view('all')}>全部<ChevronRight/></Button></h2>
    <div className="big">{ok.toLocaleString()} <small>/ {n.toLocaleString()}</small></div>
    <div ref={el} role="img" aria-label="仓库索引点阵" style={{height:74,width:'100%',minWidth:0}}/>
    <div className="key">{filters.slice(1).map((value,i)=>
      <Button variant="ghost" size="sm" key={value} className={'badge s'+i} onClick={()=>view(value)}>
        <i/>{labels[i+1]} {repos.filter(x=>x.s===i).length}
      </Button>)}</div>
  </section>
}
