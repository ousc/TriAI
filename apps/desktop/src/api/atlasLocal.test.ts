// @vitest-environment node
import {expect,it,vi} from 'vitest'
import {entry} from '../pages/documents/library'
import {anchor,links,type ManualLink} from '../pages/documents/linkStore'
import {localAtlas} from './atlasLocal'

vi.mock('../pages/documents/linkStore',async importOriginal=>({
  ...await importOriginal<typeof import('../pages/documents/linkStore')>(),links:vi.fn(),
}))

it('rechecks both saved anchors and does not infer verification from a local label',async()=>{
  const pin={name:'nodes',branch:'topic',commit:'a'.repeat(40),workspace:'space',repository:'repo-id'}
  const file=await entry('folder/src.c','start\nend')
  const scope=JSON.stringify([pin.workspace,pin.repository,pin.commit])
  const sample:ManualLink={scope,id:'one',origin:'agent',kind:'引用',created:1,
    from:await anchor(file,1,1),to:await anchor(file,2,2)}
  vi.mocked(links).mockResolvedValueOnce([sample,
    {...sample,id:'two',origin:'manual',to:{...sample.to,excerptDigest:'invalid'}},
    {...sample,id:'three',from:{...sample.from,path:'private.c'}}])
  const read=vi.fn(async()=>file.md)
  const {edges,skipped}=await localAtlas([pin],(_,__,path)=>path===file.name,read)
  expect(links).toHaveBeenCalledWith(scope,undefined,undefined)
  expect(skipped).toBe(2)
  expect(read).toHaveBeenCalledTimes(1)
  expect(edges).toHaveLength(1)
  expect(edges[0]).toMatchObject({kind:'reference',resource:'Agent 引用',status:'candidate',text:'start',targetText:'end'})
})
