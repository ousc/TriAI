import {useLayoutEffect,useMemo,useRef,useState} from 'react'
import {Minus} from 'lucide-react'
import {Button} from '@/preview/ui/button'
import type {AtlasSnapshot} from '@/api/atlasData'
import {connectivity,organizations,type Organization} from './organizations.mjs'

// Preserve contiguous components within each organization. If the screen
// has spare columns, split tall organizations into balanced continuations.
function columns(snapshot:AtlasSnapshot,count:number){
  if(!snapshot.repositories.length)return []
  const groups=connectivity(organizations(snapshot.repositories),snapshot.links).map(group=>({
    label:group.label,names:group.sections.flatMap(s=>s.names),parts:1,
  }))
  const height=(g:typeof groups[number])=>g.names.length/g.parts
  let used=groups.length
  while(used<count){
    const tallest=groups.reduce((a,b)=>height(a)>=height(b)?a:b)
    if(height(tallest)<=10)break
    tallest.parts++
    used++
  }
  const cols=Array.from({length:Math.min(count,used)},()=>({size:0,groups:[] as Organization[]}))
  for(const group of groups){
    for(let i=0;i<group.parts;i++){
      const col=cols.reduce((a,b)=>a.size<=b.size?a:b)
      const cut=(index:number)=>Math.ceil(group.names.length*index/group.parts)
      const names=group.names.slice(cut(i),cut(i+1))
      const label=group.label+' · '+group.names.length+(group.parts>1?'　'+(i+1)+'/'+group.parts:'')
      col.groups.push({label,names})
      col.size+=names.length+2
    }
  }
  return cols
}

type Props={
  snapshot:AtlasSnapshot
  zoom:number|undefined
  fit:(factor:number)=>void
  select:(repo:string)=>void
  hide:(repo:string)=>void
  selected?:string
}
export function OrganizationBoard({snapshot,zoom,fit,select,hide,selected}:Props){
  const viewport=useRef<HTMLDivElement>(null)
  const board=useRef<HTMLDivElement>(null)
  const [count,resize]=useState(4)
  const [size,measure]=useState({width:0,height:0})
  const [ratio,change]=useState(1)
  const cols=useMemo(()=>columns(snapshot,count),[snapshot,count])
  useLayoutEffect(()=>{
    const root=viewport.current!,content=board.current!
    function layout(){
      const width=root.clientWidth,height=root.clientHeight
      if(!width||!height)return
      const next=width<460?1:width<710?2:width<930?3:4
      resize(next)
      const w=content.offsetWidth,h=content.offsetHeight
      if(!w||!h)return
      const value=Math.min(1.2,(width-20)/w,(height-12)/h)
      const factor=Math.max(.15,Math.floor(value*100)/100)
      measure(old=>old.width===w&&old.height===h?old:{width:w,height:h})
      change(factor)
      fit(factor)
    }
    const observer=new ResizeObserver(layout)
    observer.observe(root);observer.observe(content)
    layout()
    return ()=>observer.disconnect()
  },[fit,cols])
  const scale=zoom??ratio
  return <div className="organization-scroll" ref={viewport} role="region" aria-label="按组织分组">
    <div className="organization-size" style={{width:size.width*scale,height:size.height*scale}}>
      <div ref={board} className="organization-board" style={{transform:'scale('+scale+')'}}>
        {cols.map((col,i)=><div key={i} className="organization-column">
          {col.groups.map(group=><section key={group.names[0]} className="organization-card" aria-label={group.label}>
            <h3>{group.label}</h3>
            {group.names.map(name=><div key={name} className="organization-repo">
              <Button variant="ghost" aria-pressed={selected===name} onClick={()=>select(name)} title={name}>
                <span>{name}</span>
              </Button>
              <Button variant="ghost" size="icon-sm" disabled={snapshot.repositories.length===1}
                aria-label={'隐藏 '+name} title="隐藏仓库" onClick={()=>hide(name)}><Minus/></Button>
            </div>)}
          </section>)}
        </div>)}
      </div>
    </div>
  </div>
}
