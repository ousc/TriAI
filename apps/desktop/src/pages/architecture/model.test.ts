import {describe,it,expect} from 'vitest'
import {directPlate,indexSnapshot,initial,project,readSnapshot,type Fact,type Snapshot} from './model'
import {neighborhoods} from './communities'
import {layout,slices,wrap} from './layout'

// Independent synthetic scope including a cycle, a conditional reverse edge,
// homonymous members and unrelated repositories. Never loaded by production.
function fixture(n=5):Snapshot{
  const repositories=Array.from({length:n},(_,i)=>({repo:'r'+i,commit:String(i),config:'fixed'}))
  const facts:Fact[]=[],edges:Snapshot['edges']=[]
  const link=(from:number,to:number,condition='x',status='verified')=>{
    const source='r'+from,target='r'+to,kind='contract'
    const evidence=[from,to].map(i=>({file:{...repositories[i],path:'file'},line:1,start:0,end:4,text:'data'}))
    const ix=facts.push({repo:source,target_repo:target,subject:'in',object:'out',stage:'AR04',kind,status,condition,evidence,attrs:{},gap:''})-1
    edges.push({source,target,kind,status,condition,supports:[ix]})
  }
  link(0,1);link(1,0);link(1,2);link(1,2);link(1,2,'y','candidate');link(2,1,'z','conflict')
  return {release:'test',repositories,facts,edges,levels:{r0:1,r1:1,r2:0},scc:[['r0','r1']],open:[]}
}

describe('architecture projection',()=>{
  it('continues to expose the internal witnesses after contracting a cycle',()=>{
    const data=indexSnapshot(readSnapshot(fixture()))
    const graph=project(data,initial())
    const cluster=graph.nodes.find(x=>x.members.includes('r0'))!
    expect(cluster.members).toEqual(['r0','r1'])
    expect(graph.edges.find(x=>x.internal)?.supports).toEqual([0,1])
    expect(graph.edges.find(x=>!x.internal&&x.status==='verified')?.supports).toEqual([2,3])
    expect(graph.nodes.some(n=>n.members.includes('r3')&&n.members.includes('r4'))).toBe(true)
    expect(graph.edges.some(e=>e.status==='candidate')).toBe(false)
    const expanded=project(data,{...initial(),expanded:new Set([cluster.id]),weak:true})
    expect(expanded.edges.filter(x=>x.status==='candidate')).toHaveLength(1)
    expect(expanded.edges.filter(x=>x.status==='conflict')).toHaveLength(1)
    expect(expanded.edges.filter(x=>x.internal)).toHaveLength(0)
  })
  it('never invents an edge through a hidden vertex or across conditions',()=>{
    const data=indexSnapshot(fixture())
    const g=project(data,{...initial(),hidden:new Set(['r1'])})
    expect(g.edges).toEqual([])
    expect(g.nodes.flatMap(n=>n.members)).not.toContain('r1')
    expect(project(data,{...initial(),condition:'y'}).edges).toEqual([])
    const filtered=project(data,{...initial(),condition:'y',weak:true})
    expect(filtered.edges.map(e=>e.supports)).toEqual([[4]])
  })
  it('distributes dozens of independent components across slices without losing evidence',()=>{
    const s=fixture()
    s.facts=Array.from({length:100},(_,i)=>({...s.facts[0],subject:'s'+i,object:'same',kind:'component',target_repo:'',status:'declared'}))
    const grouped=project(indexSnapshot(s),initial('components'))
    const group=grouped.nodes.find(n=>n.group)!
    const g=project(indexSnapshot(s),{...initial('components'),expanded:new Set([group.group!])})
    const parts=slices(g)
    expect(parts.every(p=>p.nodes.length<=24)).toBe(true)
    expect(new Set(parts.flatMap(p=>p.bundles.flatMap(b=>b.supports))).size).toBe(100)
    const drawn=layout(parts[0])
    expect(drawn).toEqual(layout(parts[0]))
    expect(drawn.routes.every(r=>!r.d.includes('NaN'))).toBe(true)
    expect(wrap('long_name'.repeat(10),20,2)).toHaveLength(2)
  })
  it('retains exact source identifiers and all members of large unconnected groups',()=>{
    const s=fixture(56)
    s.indices=[10,11,20,22,25,90]
    s.total_facts=91
    const index=indexSnapshot(readSnapshot(s))
    const g=project(index,initial())
    const loose=g.nodes.find(n=>n.members.length>2)!
    expect(loose.members).toHaveLength(53)
    const restored=project(index,{...initial(),expanded:new Set([loose.group!])})
    expect(new Set(slices(restored).flatMap(page=>page.nodes.flatMap(n=>n.members))).size).toBe(56)
    expect(()=>readSnapshot({...s,total_facts:90})).toThrow()
    expect(()=>readSnapshot({...s,indices:[10,11,20,22,25,25]})).toThrow()
  })
  it('keeps a visible inventory when every dependency is unresolved',()=>{
    const s=fixture(56)
    s.edges=s.edges.filter(e=>e.status==='candidate')
    s.scc=[]
    const g=project(indexSnapshot(s),initial())
    expect(g.nodes).toHaveLength(56)
    expect(g.edges).toHaveLength(0)
    expect(g.weak).toBe(1)
    expect(g.roots).toEqual([])
  })
  it('selects the root of the strongest proved partition without mixing in overlay evidence',()=>{
    const s=fixture()
    s.edges=s.edges.filter(e=>e.source!=='r1'||e.target!=='r0')
    const plate=directPlate(indexSnapshot(s))!
    expect(plate.graph.edges.map(e=>e.supports)).toEqual([[0]])
    expect(plate.graph.nodes.map(n=>n.title).sort()).toEqual(['r0','r1'])
    expect(wrap('communication_netmanager_base',23,2)).toEqual(['communication_','netmanager_base'])
  })
  it('keeps all directed witnesses, counterexamples and isolated nodes when clustering',()=>{
    const index=indexSnapshot(fixture(56))
    const g=project(index,{...initial('dependencies'),weak:true})
    const [slice]=slices(g,true)
    const map=neighborhoods(slice)
    const rows=map.placed.flatMap(c=>c.rows)
    expect(new Set([...map.loose.map(n=>n.id),...rows.map(r=>r.n.id)]).size).toBe(56)
    expect(rows.flatMap(r=>r.outputs.flatMap(x=>x.b.supports)).sort()).toEqual([0,1,2,3,4,5])
    expect(neighborhoods(slice)).toEqual(map)
  })
  it('rejects stale, missing or unrelated support records before presenting them',()=>{
    const s=fixture()
    s.facts[0].evidence[0].file.commit='not-the-snapshot'
    expect(()=>readSnapshot(s)).toThrow()
    const t=fixture()
    t.edges[0].supports=[999]
    expect(()=>readSnapshot(t)).toThrow()
    const v=fixture()
    v.edges[0].supports=[1]
    expect(()=>readSnapshot(v)).toThrow()
  })
})
