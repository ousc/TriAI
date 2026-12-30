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

const request={architecture:{repo:to.repo,commit:to.commit},pins:[{name:to.repo,branch:'main',commit:to.commit}]}
const code='fn read()'
const textKey=[to.repo,to.commit,to.path].join('/')
const proof={file:{repo:to.repo,path:to.path,commit:to.commit,config:'cfg'},line:1,text:code,start:0,end:code.length}
const component={repo:to.repo,stage:'AR02',kind:'component',subject:'reader',object:'Reader',condition:'',status:'declared',
  target_repo:'',gap:'',attrs:{members:JSON.stringify([to.path])},evidence:[proof]}
const hierarchy=[{repo:to.repo,commit:to.commit,config:'cfg',schema:1,rules:'1'.repeat(64),revision:'2'.repeat(64),shared:[],
  nodes:[{kind:'subsystem',parent:null,path:'lib',sample:to.path},{kind:'component',parent:0,path:'lib',fact:'reader'}]}]
const detail={release:'service',repositories:[repositories[1]],warnings:[],links:[],texts:{[textKey]:code},architecture:[component],hierarchy}
it('requests scoped native architecture with citations only for a single selected revision',async()=>{
  const invoke=provide(detail)
  expect(await loadAtlasData(request)).toMatchObject(detail)
  expect(invoke).toHaveBeenCalledWith('triai_atlas',{pins:request.pins,architectureRepo:to.repo,architectureCommit:to.commit})
  expect(await loadAtlasData({pins:request.pins})).not.toHaveProperty('texts')
  await expect(loadAtlasData({...request,pins:[]})).rejects.toThrow()
  expect(invoke).toHaveBeenCalledTimes(2)
})
it('keeps architecture on the first browser evidence page through pagination',async()=>{
  vi.stubEnv('MODE','browser')
  const link={...edge,source:to.repo,sourceCommit:to.commit,from:to.path,line:1,sourceLastLine:1,text:code,
    endLine:1,targetLastLine:1,targetText:code,kind:'interface',resource:'导入声明'}
  try{
    const fetch=vi.fn(async (_:string,{body}:{body:string})=>{
      const {offset}=JSON.parse(body)
      const result={...(offset?{release:detail.release,links:[{...link,resource:"接口"}]}:{...detail,links:[link]}),batches:[],items:[],next:offset?null:1}
      return {ok:true,json:async()=>({result})}
    })
    vi.stubGlobal('fetch',fetch)
    expect(await loadAtlasData(request)).toMatchObject({...detail,links:[link,{...link,resource:"接口"}]})
    expect(JSON.parse(fetch.mock.calls[0][1].body)).toMatchObject({architectureRepo:to.repo,architectureCommit:to.commit})
    expect(JSON.parse(fetch.mock.calls[1][1].body)).toMatchObject({architectureRepo:to.repo,architectureCommit:to.commit,offset:1})
  }finally{vi.unstubAllEnvs()}
})
it('rejects architecture from another revision, unauthorized text and quotations absent from the granted source',async()=>{
  for(const invalid of [
    {architecture:[{...component,evidence:[{...proof,file:{...proof.file,commit:from.commit}}]}]},
    {hierarchy:[{...hierarchy[0],commit:from.commit}]},
    {texts:{...detail.texts,[textKey+'.other']:code}},
    {texts:{[textKey]:'unrelated'}},
  ]){
    provide({...detail,...invalid})
    await expect(loadAtlasData(request)).rejects.toThrow()
  }
})
