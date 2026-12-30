import {expect,it} from 'vitest'
import {stackLayers,stackLevel,stackModel} from './stackModel'
import {readKnowledge} from './knowledge'

const repo='demo',commit='a'.repeat(40)
function snapshot(){
  const paths=['lib/a.cj','lib/b.cj']
  const architecture=paths.map((path,i)=>({
    stage:'AR02',kind:'component',subject:'scope'+i,object:'name'+i,repo,status:'declared',condition:'',
    evidence:[{file:{repo,commit,path},line:1,text:'package name'+i}],attrs:{kind:'package',members:JSON.stringify([path])},
  }))
  const links=[{source:repo,target:repo,sourceCommit:commit,targetCommit:commit,kind:'interface',
    relation:'导入声明',resource:'导入声明 · name1.*',count:1,status:'verified',from:paths[0],line:2,text:'import name1.*',
    to:paths[1],endLine:1,targetText:'package name1'}]
  const texts=Object.fromEntries(paths.map((p,i)=>[[repo,commit,p].join('/'),'package name'+i+(i?'':'\nimport name1.*')]))
  return {schema:'triai.atlas/1',release:commit,repositories:[{repo,commit,files:paths}],texts,links,architecture}
}
it('requires a unique owner at both import endpoints',()=>{
  const x=snapshot()
  expect(stackModel(readKnowledge(x),repo).layers.map(row=>row.map(item=>item.id))).toEqual([['scope0'],['scope1']])
  x.architecture.push({...x.architecture[1],subject:'other-namespace',attrs:{kind:'package',members:'[]'}})
  expect(stackModel(readKnowledge(x),repo).layers).toHaveLength(1)
  x.architecture.pop()
  x.architecture.push({...x.architecture[0],subject:'also-owner'})
  expect(stackModel(readKnowledge(x),repo).layers).toHaveLength(1)
})
it('never promotes provisional membership or a provisional relation',()=>{
  const x=snapshot()
  x.links[0].status='candidate'
  expect(stackModel(readKnowledge(x),repo).layers).toHaveLength(1)
  x.links[0].status='verified'
  x.architecture[1].status='candidate'
  expect(stackModel(readKnowledge(x),repo).layers).toHaveLength(1)
})
it('rejects foreign revision, absent member and missing declaration text',()=>{
  const x=snapshot()
  x.architecture[0].evidence[0].file.commit='b'.repeat(40)
  expect(()=>readKnowledge(x)).toThrow()
  x.architecture[0].evidence[0].file.commit=commit
  x.architecture[0].attrs.members='["missing"]'
  expect(()=>readKnowledge(x)).toThrow()
  x.architecture[0].attrs.members='[]'
  x.architecture[0].evidence[0].text='another'
  expect(()=>readKnowledge(x)).toThrow()
})

it('binds literal cross-directory CMake dependencies through witnessed scope only',()=>{
  const x=snapshot()
  const command=(root:string,name:string,kind:string,subject:string,object:string,condition='')=>{
    const path=(root?root+'/':'')+'CMakeLists.txt'
    if(!x.repositories[0].files.includes(path))x.repositories[0].files.push(path)
    x.texts[[repo,commit,path].join('/')]='command'
    return {repo,stage:'AR02',kind,subject,object,condition,status:'declared',
      attrs:{kind:'library',command:name,root},evidence:[{file:{repo,commit,path},line:1,text:'command'}]}
  }
  const facts=[command('a','add_library','component','a','client'),command('b','add_library','component','b','service'),
    command('a','target_link_libraries','link','a','service'),command('','add_subdirectory','subdirectory','a','a')]
  const build=()=>stackModel(readKnowledge({...x,architecture:facts,links:[]}),repo).layers
  expect(build()).toHaveLength(1)
  facts.push(command('','add_subdirectory','subdirectory','b','b'))
  expect(build()[0][0].dependencies).toEqual(['b'])
  facts.push(command('other','add_library','component','duplicate','service'))
  expect(build()).toHaveLength(1)
})

it('compresses cycles before assigning longest-path rows and keeps peers together',()=>{
  const nodes=[['d'],['b','c','d'],['c','b','d'],['e'],['u','b'],['v','c'],['w','w']]
    .map(([id,...dependencies])=>({id,name:id,kind:'module',role:'',dependencies,files:[],sources:[]}))
  for(const order of [nodes,[...nodes].reverse()]){
    const rows=stackLayers(new Map(order.map(n=>[n.id,n])))
    expect(rows.map(row=>row.map(n=>n.id).sort())).toEqual([['e','u','v','w'],['b','c'],['d']])
  }
})

it('collapses only containers and projects a concrete edge onto visible siblings',()=>{
  const x=snapshot()
  const files=['client/core/a.cj','lib/b.cj','common.h','lib/other.txt']
  const facts=x.architecture.map((f,i)=>({...f,attrs:{...f.attrs,members:JSON.stringify([files[i],'common.h'])},
    evidence:[{...f.evidence[0],file:{...f.evidence[0].file,path:files[i],config:'cfg'}}]}))
  const hierarchy=[{schema:1,repo,commit,config:'cfg',rules:commit.padEnd(64,'a'),revision:'b'.repeat(64),nodes:[
    {kind:'subsystem',path:'client',sample:files[0],parent:null},
    {kind:'group',path:'client/core',sample:files[0],parent:0},
    {kind:'package',path:'client/core',fact:'scope0',parent:1},
    {kind:'subsystem',path:'lib',sample:files[1],parent:null},
    {kind:'package',path:'lib',fact:'scope1',parent:3},
  ],shared:[['common.h',[2,4]]]}]
  const s={...x,architecture:facts,hierarchy,repositories:[{repo,commit,files}],
    links:[{...x.links[0],from:files[0],to:files[1]}],
    texts:{[[repo,commit,files[0]].join('/')]: 'package name0\nimport name1.*',[[repo,commit,files[1]].join('/')]: 'package name1'}}
  const m=stackModel(readKnowledge(s),repo)
  expect(m.layers.map(row=>row.map(n=>n.name))).toEqual([['client'],['lib']])
  const h=m.hierarchy!
  expect(m.layers[0][0].dependencySources?.get(m.layers[1][0].id)?.map(s=>s.path)).toEqual(files.slice(0,2))
  expect(h.shared.get('common.h')).toEqual(['scope0','scope1'])
  expect(h.nodes.get('scope1')?.directFiles).toEqual(['lib/b.cj'])
  expect(h.nodes.get(h.roots[1])?.directoryFiles).toEqual(['lib/other.txt'])
  expect(h.nodes.get('scope0')?.dependencies).toEqual(['scope1'])
  expect(stackLevel(m,h.roots[0]).layers.flat().map(n=>[n.id,n.dependencies])).toEqual([['scope0',[]]])
  expect(stackLevel(stackLevel(m,h.roots[0])).layers).toEqual(m.layers)
  const independent=stackModel(readKnowledge({...s,links:[]}),repo)
  expect(independent.layers).toHaveLength(1)
  expect(independent.layers.flat().every(n=>!n.dependencies.length)).toBe(true)
})

it('keeps old source-only trees navigable without forging component identity',()=>{
  const snap={repositories:[{repo,commit,files:['a/src/foo','b/src/bar']}],release:'x',links:[],warnings:[]}
  const m=stackModel(snap,repo)
  expect(m.layers.flat().map(x=>x.name)).toEqual(['a','b'])
  expect([...m.hierarchy!.nodes.values()].every(n=>!n.directFiles.length&&!n.shared.length)).toBe(true)
  expect(stackModel(snap,'absent').layers).toEqual([])
})

it('exposes both versioned endpoints for a confirmed external importer',()=>{
  const x=snapshot()
  const importer={...x.links[0],source:'user',from:'consumer.cj',line:1}
  const repositories=[...x.repositories,{repo:'user',commit,files:[importer.from]}]
  const texts={...x.texts,[['user',commit,importer.from].join('/')]:importer.text}
  const m=stackModel(readKnowledge({...x,links:[importer],repositories,texts}),repo)
  expect(m.interfaces[0].sources.map(s=>[s.repo,s.path,s.text])).toEqual([
    [repo,'lib/b.cj','package name1'],['user','consumer.cj','import name1.*']])
})

it('expands a qualified package family at its subsystem without flattening the declarations',()=>{
  const x=snapshot()
  const dirs=['engine/core/tree','engine/core/tree/alpha','engine/core/tree/beta','engine/core/tree/other']
  const names=['tree','tree.alpha','tree.beta','unrelated']
  const files=dirs.map(dir=>dir+'/src.cj')
  const architecture=files.map((path,i)=>({...x.architecture[0],subject:'p'+i,object:names[i],
    evidence:[{file:{repo,commit,path,config:'cfg'},line:1,text:'package '+names[i]}],
    attrs:{kind:'package',members:JSON.stringify([path])}}))
  const directory=(path:string,parent:number|null,sample:string)=>({path,parent,kind:parent===null?'subsystem':'group',sample})
  const hierarchy=[{schema:1,repo,commit,config:'cfg',rules:'a'.repeat(64),revision:'b'.repeat(64),shared:[],
    nodes:[directory('engine',null,files[0]),directory('engine/core',0,files[0]),
      ...dirs.map((p,i)=>directory(p,i===0?1:2,files[i])),
      ...dirs.map((path,i)=>({path,kind:'package',fact:'p'+i,parent:2+i}))]}]
  const texts=Object.fromEntries(files.map((p,i)=>[[repo,commit,p].join('/'),'package '+names[i]]))
  const m=stackModel(readKnowledge({...x,repositories:[{repo,commit,files}],texts,hierarchy,architecture,links:[]}),repo)
  const roots=m.layers.flat()
  expect(roots.map(n=>n.name)).toEqual(['engine'])
  const visible=stackLevel(m,roots[0].id).layers.flat()
  expect(visible.map(n=>n.name)).toEqual(expect.arrayContaining(['alpha','beta']))
  expect(visible.map(n=>n.name)).not.toContain('other')
  expect(visible.every(n=>!n.dependencies.length)).toBe(true)
  expect(m.hierarchy!.nodes.has('p3')).toBe(true)
})

it('keeps independent roles from extending a proved chain, and preserves the SCC',()=>{
  const node=(id:string,kind:string,dependencies:string[]=[])=>({
    id,name:id,kind,role:kind,dependencies,sources:[],files:[],children:[],category:'component' as const,
    parent:null,path:id,directFiles:[],shared:[],directoryFiles:[]})
  const nodes=new Map([
    node('a','组件',['b']),node('b','组件',['a','c']),node('c','组件'),
    node('tool','可执行目标'),node('support','库'),node('other','目录'),node('extra','辅助材料'),
  ].map(n=>[n.id,n]))
  const m=stackLevel({repo,commit,layers:[],tools:[],interfaces:[],hierarchy:{roots:[...nodes.keys()],nodes,shared:new Map()}})
  expect(m.layers.map(row=>row.map(n=>n.id))).toEqual([['tool','a','b'],['c','support']])
  expect(m.layers[0][0].levelBasis).toBe('role')
  expect(m.unplaced?.map(n=>n.id)).toEqual(['other','extra'])
  expect(m.layers[0][0].dependencies).toEqual([])
})

it('orders a conditional declaration without inventing a confirmed dependency',()=>{
  const m=stackModel(readKnowledge({...snapshot(),links:[]}),repo)
  const [target,source]=m.hierarchy!.roots
  const level=stackLevel({...m,conditionalLinks:[{source,target,name:'provider',sources:[]}]})
  expect(level.layers.map(row=>row.map(n=>n.id))).toEqual([[source],[target]])
  expect(level.layers.flat().every(n=>n.levelBasis==='conditional'&&!n.dependencies.length)).toBe(true)
  expect(m.hierarchy!.nodes.get(source)?.dependencies).toEqual([])
})
