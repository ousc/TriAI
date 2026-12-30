import type {KeyboardEvent} from 'react'
import {W,H,wrap,caption,type Bundle,type layout} from './layout'
import {status,type Family,type Vertex} from './model'

const palette:Record<Family,[string,string,string]>={
  repository:['仓库','#2961b4','#eef5ff'],assembly:['分组','#58657a','#f2f4f8'],component:['组件','#087668','#e6f7f3'],
  ability:['能力','#7d41b2','#f6eeff'],product:['产品','#af510c','#fff3e5'],procedure:['过程','#366f2c','#f0f9ed'],
  document:['规范','#a43563','#fff0f5'],environment:['构建环境','#235e80','#e4f5fa'],observation:['观察','#6555be','#f0eeff'],
  external:['开放端点','#75553d','#fff6e6'],
}
export const ink:Record<string,string>={verified:'#315ea4',declared:'#157466',candidate:'#95703f',conflict:'#c4334a',unknown:'#768095',excluded:'#969699'}
export function activate(e:KeyboardEvent<SVGGElement>,choose:()=>void){
  if(e.key==='Enter'||e.key===' '){e.preventDefault();choose()}
}
export type Pick={node:Vertex}|{bundle:Bundle}
export function Diagram({drawing,title,description,setPick,highlight,roots,overview}:{
  drawing:ReturnType<typeof layout>;title:string;description:string;setPick:(pick:Pick)=>void;highlight?:string;roots:string[];overview:boolean
}){
  const {width,height,routes,nodes,top,levels,axes}=drawing
  const labels=['verified','declared','candidate','conflict','unknown','excluded'].filter(s=>routes.some(r=>r.bundle.state===s))
  const names=new Map(nodes.map(n=>[n.id,n.title]))
  return <svg xmlns="http://www.w3.org/2000/svg" width={width} height={height} viewBox={'0 0 '+width+' '+height}
    role="group" aria-label={title} className="ar-diagram" fontFamily="Inter, -apple-system, BlinkMacSystemFont, 'PingFang SC', 'Noto Sans CJK SC', sans-serif">
    <title>{title}</title><desc>{description}</desc>
    <defs>
      {Object.entries(ink).map(([id,color])=><marker key={id} id={'ar-arrow-'+id} markerWidth="6" markerHeight="6" refX="5.8" refY="3" orient="auto">
        <path d="M0 0 L6 3 L0 6 Z" fill={color}/>
      </marker>)}
    </defs>
    <rect width={width} height={height} fill="#fff"/>
    <text x="34" y="38" fontSize="22" fontWeight="650" fill="#18283c">{title}</text>
    <text x="34" y="62" fontSize="12" fill="#5a6a7e">{description}</text>
    {labels.map((s,i)=><g key={s} transform={'translate('+(width-24-((labels.length-i)*88))+',32)'}>
      <path d="M0 0 H23" stroke={ink[s]} strokeDasharray={['candidate','unknown','excluded'].includes(s)?'4 3':undefined} strokeWidth="2"/>
      <text x="29" y="4" fill="#5a687d" fontSize="12">{status(s)}</text>
    </g>)}
    {!nodes.length&&<text x="34" y={top+80} fontSize="16" fill="#64738b">当前条件下没有可见关系</text>}
    {axes.map((x,i)=><g key={i}>
      <rect x={x-14} y={top-14} width={W+28} height={height-top-16} rx="14" fill="#f7f9fc"/>
      {overview&&<text x={x} y={height-12} fill="#657489" fontSize="11">依赖层 {Math.abs(levels[i])}</text>}
    </g>)}
    {routes.map(({bundle:b,d,leader})=>{
      const id=Object.hasOwn(ink,b.state)?b.state:'unknown'
      const selected=b.id===highlight||b.source===highlight||b.target===highlight
      return <g key={b.id} fill="none" stroke={ink[id]} strokeWidth={selected?3:1.7}
        strokeDasharray={['candidate','unknown','excluded'].includes(id)?'6 4':undefined} strokeLinejoin="round">
        {leader&&<path d={leader}/>}
        <path d={d} markerEnd={'url(#ar-arrow-'+id+')'}/>
      </g>
    })}
    {routes.map(({bundle:b,x,y,d})=>{
      const choose=()=>setPick({bundle:b})
      const text=names.get(b.source)+' → '+names.get(b.target)+' · '+caption(b)+' · '+status(b.state)
      const color=Object.hasOwn(ink,b.state)?ink[b.state]:ink.unknown
      return <g key={b.id} role="button" tabIndex={0} cursor="pointer" onClick={choose} onKeyDown={e=>activate(e,choose)} aria-label={text}>
        <title>{text}</title>
        <path d={d} fill="none" stroke="transparent" strokeWidth="12"/>
        <rect x={x-74} y={y-12} width="148" height="24" rx="7" fill="#fff" stroke={highlight===b.id?color:'#dbe3ee'}/>
        <text x={x} y={y+4} fontSize="12" fontWeight="550" fill={color} textAnchor="middle">
          {b.state==='conflict'?'! ':''}{caption(b)}
        </text>
      </g>
    })}
    {nodes.map(n=>{
      const [tag,color,tint]=palette[n.family]
      const choose=()=>setPick({node:n})
      const name=wrap(n.title,23,2)
      const selected=highlight===n.id
      return <g key={n.id} role="button" tabIndex={0} aria-label={tag+' '+n.title} cursor="pointer"
        transform={'translate('+n.x+' '+n.y+')'} onClick={choose} onKeyDown={e=>activate(e,choose)}>
        <title>{n.title+' · '+n.note}</title>
        <rect width={W} height={H} rx="11" fill={selected?tint:'#fff'} stroke={selected?color:'#cedae9'} strokeWidth={selected?2.5:1.3}/>
        <rect width="5" height="13" x="14" y="11" rx="2" fill={color}/>
        <text x="25" y="22" fill={color} fontWeight="600" fontSize="12">{tag}{roots.includes(n.id)?' · 根节点':''}</text>
        <text x={W-14} y="22" textAnchor="end" fontSize="11" fill="#64738b">{n.facts.length} 项{n.group?'  +':''}</text>
        {name.map((s,i)=><text key={i} x="14" y={(name.length===1?53:44)+19*i} fill="#18283c" fontWeight="620" fontSize="15.5">{s}</text>)}
        <text x="14" y="83" fill="#586a81" fontSize="12">{wrap(n.note,30,1)[0]}</text>
      </g>
    })}
  </svg>
}
