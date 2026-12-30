import {wrap,type Slice,type Bundle} from './layout'
import type {Vertex} from './model'

// Group for presentation by greedy modularity on the undirected projection.
// The directed records themselves survive unchanged, including reverse
// edges, counterevidence and all original witnesses.
export function neighborhoods({nodes,bundles}:Slice){
  const out=new Map<string,Bundle[]>(),degree=new Map<string,number>()
  const pair=new Map<string,Set<string>>()
  for(const b of bundles){
    const row=out.get(b.source)??[]
    row.push(b)
    out.set(b.source,row)
    if(b.source===b.target)continue
    for(const [a,z] of [[b.source,b.target],[b.target,b.source]]){
      const links=pair.get(a)??new Set()
      links.add(z);pair.set(a,links);degree.set(a,links.size)
    }
  }
  const ordered=nodes.slice().sort((a,b)=>(degree.get(b.id)??0)-(degree.get(a.id)??0)||a.title.localeCompare(b.title,'en'))
  const groups=ordered.map(n=>({items:[n],volume:degree.get(n.id)??0}))
  const volume=groups.reduce((s,g)=>s+g.volume,0)
  for(;;){
    let score=0,from=0,to=0
    for(let i=0;i<groups.length;i++){
      const a=groups[i]
      if(!a.volume)continue
      for(let j=i+1;j<groups.length;j++){
        const b=groups[j]
        if(!b.volume||a.items.length+b.items.length>9)continue
        let links=0
        for(const x of a.items)for(const y of b.items)if(pair.get(x.id)?.has(y.id))links++
        const gain=links*volume-a.volume*b.volume
        if(gain>score){score=gain;from=j;to=i}
      }
    }
    if(!score)break
    const item=groups.splice(from,1)[0]
    groups[to].volume+=item.volume
    groups[to].items.push(...item.items)
  }
  const members=new Map<string,Vertex>(nodes.map(n=>[n.id,n]))
  const cards=groups.filter(g=>g.items.some(n=>out.has(n.id))).map((g,i)=>{
    const items=g.items.filter(n=>out.has(n.id)).sort((a,b)=>a.layer-b.layer||ordered.indexOf(a)-ordered.indexOf(b))
    const rows=items.map(n=>{
      const outputs=out.get(n.id)!.map(b=>({b,node:members.get(b.target)!}))
      const stops:number[]=[]
      let height=0
      for(let j=0;j<outputs.length;j+=2){
        stops.push(height)
        height+=Math.max(36,...outputs.slice(j,j+2).map(x=>wrap(x.node.title,22,Infinity).length*14+10))
      }
      const sourceHeight=Math.max(38,wrap(n.title,22,Infinity).length*14+8)
      return {n,outputs,stops,sourceHeight,height:Math.max(sourceHeight,height)+12}
    })
    return {i,rows,heading:g.items[0].title,height:rows.reduce((s,r)=>s+r.height,50)}
  })
  const loose=ordered.filter(n=>!out.has(n.id))
  const lanes=[0,0]
  const placed:(typeof cards[number]&{lane:number;y:number;continued:boolean})[]=[]
  const ideal=cards.reduce((sum,c)=>sum+c.height+16,0)/2
  function add(card:typeof cards[number],lane:number,continued=false){
    placed.push({...card,lane,y:lanes[lane],continued})
    lanes[lane]+=card.height+16
  }
  for(const card of cards){
    const lane=lanes[0]>lanes[1]?1:0
    if(lanes[lane]+card.height>ideal+80&&card.rows.length>2){
      let gap=Infinity,total=50,split=0
      for(let j=0;j<card.rows.length-1;j++){
        total+=card.rows[j].height
        const distance=Math.abs(ideal-lanes[lane]-total)
        if(distance<gap){split=j+1;gap=distance}
      }
      for(const [index,rows] of [card.rows.slice(0,split),card.rows.slice(split)].entries()){
        add({...card,rows,height:rows.reduce((h,r)=>h+r.height,50)},index?1-lane:lane,!!index)
      }
    }else add(card,lane)
  }
  return {placed,loose,bottom:Math.max(...lanes)}
}
