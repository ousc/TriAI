// @vitest-environment node
import {afterEach,beforeEach,expect,test,vi} from 'vitest'
import {crossEvidence,exportCrossLinks} from './crossEvidence'
import {localRepositories} from '../../browser-dev/local'

vi.mock('../../browser-dev/local',()=>({localRepositories:vi.fn()}))
const source={repo:'spec',path:'docs/Types.md',commit:'1'.repeat(40),start:7,end:7}
const target={repo:'impl',path:'lib/ops.cpp',commit:'2'.repeat(40),start:21,end:21}
const next='3'.repeat(40)
const signal=new AbortController().signal
const make=()=>crossEvidence(JSON.stringify([source.repo,source.commit]),source,'codex')
const kind='关联',claim='整数溢出策略'
const granted=[source,target].map(s=>({name:s.repo,repoId:s.commit.padEnd(64,'a'),branches:[{name:'main',commit:s.commit}]}))
let revoked=false,changed=false,moved=false,removed=false
const objects=new Map<string,any>()

beforeEach(()=>{
  objects.clear()
  revoked=changed=moved=removed=false
  vi.mocked(localRepositories).mockImplementation(async()=>[
    granted[0],...revoked?[]:moved?[{...granted[1],branches:[{name:'main',commit:next}]}]:[granted[1]]
  ])
  vi.stubGlobal('fetch',vi.fn(async(_url:string,init:RequestInit)=>{
    const req=JSON.parse(String(init.body))
    if(req.op==='locate'&&removed)return Response.json({error:'STALE'})
    const row=req.repo==='spec'?{...source,text:'溢出时抛出异常',digest:'a'.repeat(64)}:
      {...target,text:'raise();',digest:(changed?'f':'b').repeat(64)}
    if(req.op==='locate')Object.assign(row,{commit:next,start:29,end:29})
    return Response.json({result:row})
  }))
  vi.stubGlobal('window',new EventTarget())
  // Exercise proposal semantics independently from browser transaction scheduling.
  vi.stubGlobal('indexedDB',{open:()=>{
    const store={
      put:(item:any)=>objects.set(item.id,item),
      get:(id:string)=>({result:objects.get(id)}),
      getAll:()=>({result:[...objects.values()]}),
      index:()=>({getAll:(k:string)=>({result:[...objects.values()].filter(x=>x.keys.includes(k))})}),
    }
    const tx={objectStore:()=>store,oncomplete:()=>{}}
    const request={result:{transaction:()=>tx,close:()=>{}},onsuccess:()=>{}}
    queueMicrotask(()=>{request.onsuccess();tx.oncomplete()})
    return request
  }})
})
afterEach(()=>vi.unstubAllGlobals())

test('only issued, turn-local handles bind independently re-read evidence',async()=>{
  const tools=make()
  const {handle}=await tools('source.inspect',target,signal) as {handle:string}
  expect(handle).toBeTruthy()
  expect(await make()('source.relate',{kind,claim,handle},signal)).toHaveProperty('error')
  changed=true
  expect(await tools('source.relate',{kind,claim,handle},signal)).toHaveProperty('error')
  expect(objects.size).toBe(0)
})

test('revalidates moves, suppresses invalidated evidence and preserves the historical candidate',async()=>{
  const tools=make()
  const {handle}=await tools('source.inspect',target,signal) as {handle:string}
  const result=await tools('source.relate',{kind,claim,handle},signal)
  expect(result).toMatchObject({saved:true,status:'candidate',from:source,to:target})
  expect(await tools('source.relate',{kind,claim,handle},signal)).toHaveProperty('error')
  expect(await exportCrossLinks([source])).toEqual([])
  expect(await exportCrossLinks([source,target])).toHaveLength(1)
  moved=changed=true
  expect(await tools('source.relations',{},signal)).toMatchObject({
    items:[{status:'review',to:{commit:next,start:29}}],stale:0,
  })
  removed=true
  expect(await tools('source.relations',{},signal)).toMatchObject({items:[],stale:1})
  expect(await tools('source.relations',{history:true},signal)).toMatchObject({items:[{status:'historical',to:target}]})
  revoked=true
  expect(await tools('source.relations',{history:true},signal)).toMatchObject({items:[]})
})
