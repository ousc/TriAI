// @vitest-environment jsdom
import {afterEach,expect,it,vi} from 'vitest'
import {loadAtlasData,loadAtlasLinks,projectEvidence,readAtlasFile} from './atlasData'

const from={repo:'docs',commit:'d'.repeat(40),path:'spec/item.md',start:2,end:4,excerpt:'A rule'}
const to={repo:'src',commit:'e'.repeat(40),path:'lib/item.c',start:6,end:6,excerpt:'if (a)'}
const record={from,to,kind:'条款实现',stream:'docs',status:'candidate',claim:'condition'} as const
const edge=projectEvidence(record)
const repositories=[from,to].map(({repo,commit,path})=>({repo,commit,files:[path],branch:'main',includeDirs:[path.split('/')[0]]}))
const snapshot={repositories,release:'test',links:[edge],warnings:[],body:'Contents'}
function provide(data:unknown){
  const invoke=vi.fn(async()=>data)
  vi.stubGlobal('__TAURI_INTERNALS__',{invoke})
  return invoke
}
afterEach(()=>vi.unstubAllGlobals())
it('projects both exact endpoints without promoting candidates',()=>{
  expect(edge).toMatchObject({line:2,sourceLastLine:4,endLine:6,targetCommit:to.commit,sourceCommit:from.commit,
    kind:'doccode',status:'candidate',resource:'对应实现 · condition'})
  expect(projectEvidence({...record,to:{...to,path:'guide.md'}}).kind).toBe('docs')
  expect(projectEvidence({...record,kind:'call',stream:'code'}).kind).toBe('call')
  expect(projectEvidence({...record,kind:'ffi',stream:'code'}).kind).toBe('interface')
})
it('retrieves the same record from the map, document, and source file',async()=>{
  const invoke=provide({...snapshot,links:[edge,edge]})
  const pins=repositories.map(({repo,branch,commit})=>({name:repo,branch,commit}))
  expect((await loadAtlasData({pins})).links).toEqual([edge])
  expect(invoke).toHaveBeenCalledWith('triai_atlas',{pins})
  expect(await loadAtlasLinks(from)).toEqual([edge])
  expect(await loadAtlasLinks(to)).toEqual([edge])
  expect(await readAtlasFile(to)).toBe('Contents')
})
it('fails closed for a different selected branch, revision or ungranted endpoint',async()=>{
  provide(snapshot)
  await expect(loadAtlasData({pins:[{name:from.repo,branch:'new',commit:from.commit}]})).rejects.toThrow('BAD_FRAME')
  await expect(loadAtlasLinks({...to,commit:from.commit})).rejects.toThrow('FORBIDDEN')
  provide({...snapshot,links:[{...edge,to:'internal/secret.c'}]})
  await expect(loadAtlasLinks(from)).rejects.toThrow('BAD_FRAME')
  await expect(loadAtlasData()).rejects.toThrow('BAD_FRAME')
})
it('ignores a cancelled read before any native request',async()=>{
  const invoke=provide(snapshot)
  await expect(loadAtlasData({signal:AbortSignal.abort()})).rejects.toThrow()
  expect(invoke).not.toHaveBeenCalled()
})
