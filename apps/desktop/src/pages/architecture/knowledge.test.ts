// @vitest-environment jsdom
import {expect,it} from 'vitest'
import {loadBuildLinks,setBuildSnapshot} from '../../api/atlasBuild'
import {readKnowledge} from './knowledge'

const commit='1'.repeat(40)
const pins=['core','client'].map(name=>({name,branch:'main',commit,files:['src/build']}))
const repositories=pins.map(({name,files})=>({repo:name,commit,config:'release',files}))
const evidence=repositories.map(({files,...pin})=>({file:{...pin,path:files[0]},start:0,end:3,line:1,text:'dep'}))
const edge={source:'core',target:'client',kind:'gn-external',status:'verified',supports:[0],condition:''}
const fact={stage:'AR04',kind:'contract',repo:'core',target_repo:'client',subject:'',object:'',condition:'',gap:'',
  status:'verified',attrs:{resource_kind:edge.kind},evidence}
const snapshot={repositories,release:commit,facts:[fact],edges:[edge],levels:{},scc:[],open:[]}

it('limits both ends to visible paths and revisions',async()=>{
  expect(setBuildSnapshot(snapshot)).toBe(1)
  expect(await loadBuildLinks(pins)).toHaveLength(1)
  expect(await loadBuildLinks([pins[0],{...pins[1],files:[]}])).toEqual([])
  expect(await loadBuildLinks([pins[0],{...pins[1],commit:'2'.repeat(40)}])).toEqual([])
  expect(await loadBuildLinks([pins[0],{...pins[1],includeDirs:['other']}])).toEqual([])
  expect(setBuildSnapshot({...snapshot,facts:[{...fact,gap:'missing'}]})).toBe(0)
  expect(await loadBuildLinks(pins)).toEqual([])
})

it('validates cited lines against included texts even for older revisions',async()=>{
  setBuildSnapshot(snapshot)
  const links=await loadBuildLinks(pins)
  setBuildSnapshot(undefined)
  const texts=Object.fromEntries(pins.map(p=>[p.name+'/'+p.commit+'/src/build','dep']))
  const pkg={...snapshot,schema:'triai.atlas/1',links,texts}
  expect(readKnowledge(pkg).links).toHaveLength(1)
  expect(()=>readKnowledge({...pkg,links:[{...links[0],endLine:2}]})).toThrow()
  expect(()=>readKnowledge({...pkg,links:[{...links[0],targetCommit:'3'.repeat(40)}]})).toThrow()
  expect(()=>readKnowledge({...pkg,links:[{...links[0],text:'wrong'}]})).toThrow()
  expect(()=>readKnowledge({...pkg,repositories:[{...repositories[0],files:['../file']}]})).toThrow()
})
