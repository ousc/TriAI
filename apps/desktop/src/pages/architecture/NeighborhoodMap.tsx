import {useMemo} from 'react'
import {neighborhoods} from './communities'
import {wrap,caption,type Slice} from './layout'
import {status,type Vertex} from './model'
import {activate,ink,type Pick} from './Diagram'

const colors=['#215db0','#197468','#7341ab','#a24c27','#356987','#5149a6']
function lines(node:Vertex,max:number,x:number,y:number,color:string,size=13){
  const name=wrap(node.title,max,Infinity)
  return name.map((line,i)=><text key={i} x={x} y={y+4+(i-(name.length-1)/2)*14} fontSize={size} fontWeight="550" fill={color}>{line}</text>)
}
export function NeighborhoodMap({slice,title,description,setPick,highlight}:{
  slice:Slice;title:string;description:string;setPick:(p:Pick)=>void;highlight?:string
}){
  const {placed,loose,bottom}=useMemo(()=>neighborhoods(slice),[slice])
  const width=1392,height=98+bottom+(loose.length?56+Math.ceil(loose.length/5)*44:0)+24
  const linked=new Set([highlight])
  for(const b of slice.bundles)if(b.id===highlight||b.source===highlight||b.target===highlight){linked.add(b.source);linked.add(b.target)}
  const nodeButton=(n:Vertex,x:number,y:number,w:number,h=38)=>{
    const choose=()=>setPick({node:n})
    return <g key={n.id} role="button" tabIndex={0} cursor="pointer" aria-label={n.title} onClick={choose} onKeyDown={e=>activate(e,choose)}>
      <title>{n.title+' · '+n.note}</title>
      <rect x={x} y={y-h/2} width={w} height={h} rx="7" fill={linked.has(n.id)?'#dbeafe':'#f1f5fa'} stroke={highlight===n.id?'#235ebe':'none'}/>
      {lines(n,w>200?31:22,x+9,y,'#152f50')}
    </g>
  }
  return <svg xmlns="http://www.w3.org/2000/svg" className="ar-diagram" role="group" aria-label={title}
    width={width} height={height} viewBox={'0 0 '+width+' '+height} fontFamily="-apple-system,BlinkMacSystemFont,'PingFang SC',sans-serif">
    <title>{title}</title><desc>{description}</desc>
    <rect width={width} height={height} fill="#f6f8fb"/>
    <text x="28" y="41" fontSize="24" fontWeight="650" fill="#142c49">{title}</text>
    <text x="28" y="69" fontSize="14" fill="#50657c">{description}</text>
    <text x={width-28} y="38" textAnchor="end" fontSize="15" fontWeight="550" fill="#253f61">使用方 → 提供方　·　按直接连接分组</text>
    <text x={width-28} y="67" textAnchor="end" fontSize="13" fill="#50657c">数字为收录的支持记录　+ 表示有省略　·　虚线为待核验等记录　·　红色为冲突</text>
    {placed.map(({i,lane,y,height,heading,rows,continued})=>{
      let top=44
      const color=colors[i%colors.length]
      return <g key={i+'-'+lane} transform={'translate('+(24+lane*680)+' '+(98+y)+')'}>
        <rect width="664" height={height} rx="13" fill="#fff" stroke="#dfe6ef"/>
        <circle cx="22" cy="23" r="5" fill={color}/>
        <text x="36" y="28" fill={color} fontSize="15" fontWeight="650">{heading} 关联组{continued?' · 续':''}</text>
        <text x="646" textAnchor="end" y="28" fontSize="12" fill="#536b86">{rows.reduce((a,r)=>a+r.outputs.length,0)} 组连线</text>
        {rows.map(({n,outputs,height,stops,sourceHeight})=>{
          const y=top;top+=height
          const mid=y+height/2
          return <g key={n.id} opacity={highlight&&!linked.has(n.id)?.56:1}>
            <path d={'M16 '+y+' h632'} stroke="#edf1f5"/>
            {nodeButton(n,14,mid,185,sourceHeight)}
            <path d={'M205 '+mid+' h16 m-5 -5 l5 5 -5 5'} fill="none" stroke={color} strokeWidth="1.6" strokeLinecap="round"/>
            {outputs.map(({b,node},j)=>{
              const x=230+j%2*212,k=Math.floor(j/2)
              const box=(stops[k+1]??height-12)-stops[k]-4
              const cy=y+8+stops[k]+box/2
              const highlightEdge=highlight===b.id||b.source===highlight||b.target===highlight
              const text=n.title+' → '+node.title+' · '+caption(b)+' · '+status(b.state)
              const choose=()=>setPick({bundle:b})
              const color=ink[b.state]??ink.unknown
              const weak=!['verified','declared','conflict'].includes(b.state)
              return <g key={b.id} role="button" tabIndex={0} cursor="pointer" aria-label={text} onClick={choose} onKeyDown={e=>activate(e,choose)}>
                <title>{text}</title>
                <rect x={x} y={cy-box/2} width="206" height={box} rx="6" fill={highlightEdge?'#e7f1ff':'#fff'}
                  stroke={highlightEdge||weak||b.state==='conflict'?color:'#dbe4ef'} strokeWidth={highlightEdge?2:1} strokeDasharray={weak?'4 3':undefined}/>
                {lines(node,22,x+7,cy,color,12)}
                <text x={x+198} y={cy+4} textAnchor="end" fontSize="11" fill={color}>{b.supports.length}{b.relations.some(r=>r.hidden)?'+':''}</text>
              </g>
            })}
          </g>
        })}
      </g>
    })}
    {!!loose.length&&<g transform={'translate(24 '+(98+bottom)+')'}>
      <text x="0" y="23" fontSize="15" fontWeight="600" fill="#394e67">本图其余节点 · {loose.length}</text>
      {loose.map((n,i)=>nodeButton(n,i%5*270,57+Math.floor(i/5)*44,260))}
    </g>}
  </svg>
}
