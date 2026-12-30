import {expect,it} from 'vitest'
import {readKnowledge} from './knowledge'
function fixture(){
  const repo='library',commit='1'.repeat(40),config='dev'
  const path='lib/a.cpp',file={repo,commit,config,path}
  const architecture=['one','two'].map(subject=>({
    subject,repo,stage:'AR02',object:subject,kind:'component',status:'declared',condition:'',
    evidence:[{file,line:1,text:'namespace x'}],attrs:{kind:'library',members:JSON.stringify([path])},
  }))
  const dir={kind:'subsystem',path:'lib',sample:path,parent:null}
  const nodes=[dir,...architecture.map(a=>({kind:'component',fact:a.subject,path:'lib',parent:0}))]
  return {schema:'triai.atlas/1',release:commit,repositories:[{repo,commit,files:[path]}],texts:{[[repo,commit,path].join('/')]: 'namespace x'},
    links:[],architecture,hierarchy:[{schema:1,repo,commit,config,rules:'1'.repeat(64),revision:'a'.repeat(64),nodes,shared:[[path,[1,2]]]}]}
}
it('retains scoped sharing without inventing dependencies',()=>{
  const x=fixture()
  expect(readKnowledge(x).hierarchy).toEqual(x.hierarchy)
  expect(readKnowledge(x).links).toHaveLength(0)
  x.hierarchy[0].shared=[]
  expect(()=>readKnowledge(x)).toThrow()
})
it('rejects a cyclic directory, unbound occurrence and stale pin',()=>{
  const x=fixture()
  x.hierarchy[0].nodes[1].parent=1
  expect(()=>readKnowledge(x)).toThrow()
  x.hierarchy[0].nodes[1].parent=0
  x.hierarchy[0].nodes.pop()
  expect(()=>readKnowledge(x)).toThrow()
  const y=fixture()
  y.hierarchy[0].commit='2'.repeat(40)
  expect(()=>readKnowledge(y)).toThrow()
})
