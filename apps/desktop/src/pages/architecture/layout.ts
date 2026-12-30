import type {Arc,Graph,Vertex} from './model'
import {label} from './model'

export type Bundle={id:string;source:string;target:string;state:string;relations:Arc[];supports:number[]}
export type Slice={nodes:Vertex[];bundles:Bundle[]}
export const W=230,H=96
const X=196,Y=36
export function wrap(value:string,max:number,count:number){
  const lines:string[]=[]
  let width=0,line=''
  for(const c of value.replace(/\s+/g,' ')){
    const w=/[^\x20-\x7e]/.test(c)?2:1
    if(width+w>max){
      if(lines.length===count-1)return [...lines,line.slice(0,-1)+'…']
      const split=Math.max(...['_','/','-',' '].map(mark=>line.lastIndexOf(mark)))+1
      if(split>=max/2&&/^[ -~]+$/.test(line)){
        lines.push(line.slice(0,split));line=line.slice(split);width=line.length
      }else{lines.push(line);line='';width=0}
    }
    line+=c;width+=w
  }
  return [...lines,line]
}

// Visual bundling preserves the exact typed, conditional edge groups and their
// witnesses. No path through an omitted vertex becomes a shortcut.
export function slices(graph:Graph,compact=false){
  const result:Slice[]=[]
  const index=new Map(graph.nodes.map(n=>[n.id,n]))
  const linked=new Set<string>()
  const groups=new Map<string,Bundle>()
  for(const e of graph.edges){
    const id=JSON.stringify([e.source,e.target,e.status])
    let b=groups.get(id)
    if(!b)groups.set(id,b={id,source:e.source,target:e.target,state:e.status,relations:[],supports:[]})
    b.relations.push(e)
    for(const i of e.supports)b.supports.push(i)
    linked.add(e.source);linked.add(e.target)
  }
  let nodes=new Map<string,Vertex>(),bundles:Bundle[]=[]
  function flush(){
    if(nodes.size)result.push({nodes:[...nodes.values()],bundles})
    nodes=new Map();bundles=[]
  }
  for(const b of groups.values()){
    b.supports=[...new Set(b.supports)]
    if(bundles.length>=(compact?160:36)||nodes.size+Number(!nodes.has(b.source))+Number(!nodes.has(b.target))>(compact?80:24))flush()
    for(const n of [b.source,b.target])nodes.set(n,index.get(n)!)
    bundles.push(b)
  }
  for(const n of graph.nodes)if(!linked.has(n.id)){
    if(nodes.size>=(compact?80:24))flush()
    nodes.set(n.id,n)
  }
  flush()
  return result.length?result:[{nodes:[],bundles:[]}]
}
export function caption(b:Bundle){
  const kinds=[...new Set(b.relations.map(e=>label(e.kind)))]
  const head=wrap(kinds[0],13,1)[0]
  return head+(kinds.length>1?' +'+(kinds.length-1):'')+' · '+b.supports.length+(b.relations.some(e=>e.hidden)?'+':'')
}
type Placed=Vertex&{x:number;y:number;col:number}
type Route={bundle:Bundle;d:string;leader?:string;x:number;y:number}
export function layout({nodes,bundles}:Slice){
  const groups=new Map<number,Vertex[]>()
  for(const v of nodes){
    const level=groups.get(v.layer)??[]
    level.push(v);groups.set(v.layer,level)
  }
  const levels=[...groups.keys()].sort((a,b)=>a-b)
  const cols=levels.map(i=>groups.get(i)!.sort((a,b)=>a.id<b.id?-1:a.id>b.id?1:0))
  // Unordered peers occupy parallel columns on wide, single-level maps.
  // These are visual lanes only. Their dependency level remains identical.
  if(cols.length===1&&cols[0].length>1){
    const level=levels[0],peers=cols[0]
    const weight=(id:string)=>bundles.reduce((s,e)=>s+Number(e.source===id)-Number(e.target===id),0)
    peers.sort((a,b)=>weight(b.id)-weight(a.id))
    const split=Math.ceil(peers.length/(bundles.length?2:Math.min(4,Math.ceil(Math.sqrt(peers.length)))))
    for(let i=split;i<peers.length;i+=split){cols.push(peers.slice(i,i+split));levels.push(level)}
    cols[0]=peers.slice(0,split)
  }
  const col=new Map<string,number>()
  cols.forEach((c,i)=>c.forEach(n=>col.set(n.id,i)))
  const neighbors=(v:Vertex)=>bundles.flatMap(b=>b.source===v.id?[b.target]:b.target===v.id?[b.source]:[])
  // Alternating median sweeps minimize crossings without perturbing layer semantics.
  for(let pass=0;pass<6;pass++){
    const dir=pass%2?-1:1
    for(let k=dir===1?1:cols.length-2;k>=0&&k<cols.length;k+=dir){
      const weight=new Map<string,number>()
      for(const [r,n] of cols[k].entries()){
        const at=neighbors(n).filter(id=>col.get(id)===k-dir)
          .map(id=>cols[k-dir].findIndex(x=>x.id===id)).sort((a,b)=>a-b)
        weight.set(n.id,at.length?(at[Math.floor(at.length/2)]+at[Math.floor((at.length-1)/2)])/2:r)
      }
      cols[k].sort((a,b)=>weight.get(a.id)!-weight.get(b.id)!)
    }
  }
  const direct=new Map<number,Bundle[]>(),sides=new Map<number,Bundle[]>(),over:Bundle[]=[]
  for(const b of bundles){
    const a=col.get(b.source)!,z=col.get(b.target)!,distance=Math.abs(z-a)
    if(distance>1){over.push(b);continue}
    const list=distance===1?direct:sides
    const k=Math.min(a,z)
    const items=list.get(k)??[]
    items.push(b);list.set(k,items)
  }
  const top=104+over.length*30
  const pad=cols.length===1&&!bundles.length?280:34
  const height=Math.max(240,...cols.map(c=>c.length*(H+Y)-Y),...[...direct.values(),...sides.values()].map(v=>v.length*30+20))
  const pos=new Map<string,Placed>()
  const axes:number[]=[]
  let left=pad
  cols.forEach((c,i)=>{
    axes.push(left)
    const extra=Math.min(40,(height-c.length*H-Y*(c.length-1))/c.length)
    c.forEach((n,j)=>pos.set(n.id,{...n,col:i,x:left,y:top+(height-H)/2+(j-(c.length-1)/2)*(H+Y+extra)}))
    left+=W+(sides.has(i)?X:0)+(i<cols.length-1?(bundles.length?X:42):0)
  })
  const mid=(id:string)=>pos.get(id)!.y+H/2
  const routes:Route[]=[]
  const directBundles=[...direct.entries(),...sides.entries()]
  for(const [i,items] of directBundles){
    const local=sides.get(i)===items
    const x=axes[i]+W+X/2+(sides.has(i)&&!local?X:0)
    const ordered=items.slice().sort((a,b)=>(mid(a.source)+mid(a.target))-(mid(b.source)+mid(b.target)))
    const fanOut=!local&&new Set(items.map(e=>e.source)).size===1
    let last=top-12
    ordered.forEach((bundle,j)=>{
      const a=pos.get(bundle.source)!,b=pos.get(bundle.target)!
      const self=bundle.source===bundle.target
      const sy=mid(a.id)-(self?19:0),ty=mid(b.id)+(self?19:0)
      const y=last=Math.min(top+height-15-30*(items.length-1-j),Math.max(last+30,fanOut?ty:Math.round((sy+ty)/2)))
      const right=a.x<=b.x
      const sx=a.x+(right?W:0),tx=b.x+(local||!right?W:0)
      const c1=sx+(right?1:-1)*(22+j%5*6),c2=tx+(local||!right?1:-1)*(23+(j+2)%5*6)
      let d='M'+sx+' '+sy+' C'+c1+' '+sy+' '+c1+' '+y+' '+x+' '+y+' C'+c2+' '+y+' '+c2+' '+ty+' '+tx+' '+ty
      let leader
      if(local){
        const joint=tx+26+j%4*6
        d='M'+sx+' '+sy+' Q'+joint+' '+sy+' '+joint+' '+(sy+(ty-sy)*.25)+' V'+(ty-(ty-sy)*.25)+' Q'+joint+' '+ty+' '+tx+' '+ty
        leader='M'+joint+' '+((sy+ty)/2)+' L'+(x-40)+' '+y
      }
      routes.push({bundle,d,leader,x:local?x+18:x,y})
    })
  }
  over.forEach((bundle,j)=>{
    const a=pos.get(bundle.source)!,b=pos.get(bundle.target)!
    const y=96+j*30,dir=Math.sign(b.x-a.x)
    const sx=a.x+(dir===1?W:0),tx=b.x+(dir===1?0:W)
    const l=sx+dir*(22+6*(j%5)),r=tx-dir*(22+6*(j%5))
    const sy=mid(a.id)-22,ty=mid(b.id)-22
    routes.push({bundle,x:(l+r)/2,y,d:'M'+sx+' '+sy+' H'+l+' V'+y+' H'+r+' V'+ty+' H'+tx})
  })
  return {width:Math.max(790,left+pad),height:top+height+48,nodes:[...pos.values()],routes,top,axes,levels}
}
