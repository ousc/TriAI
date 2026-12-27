import {expect,test} from 'vitest'
import {createService,type Frame,type Service} from './contracts'
import {positionHoney} from './positionHoney'

const pin={workspace:'w',release:'a'}
const file='9007199254740992'
const entity='9007199254740993'
const honey_id='08af'.repeat(16)
const select={op:'select',rows:[[file,entity]],next_cursor:null}
const summary={view:'summary',relation:'R04',args:[file,entity],member:true,honey_id}
const selected={...pin,result:select}
const explained={...pin,rule_version:'triai/1',result:summary}

test('selects by position and binds the exact R04 summary to the same pinned release',async()=>{
  const requests:Frame[]=[]
  const {signal}=new AbortController()
  const scope={...pin,targets:['7']}
  const service=createService({protocol:1,async send(frame,received){
    expect(received).toBe(signal)
    requests.push(frame)
    scope.release='new'
    return {id:frame.id,result:frame.op==='query'?selected:explained}
  }})
  await expect(positionHoney(service,scope,entity,signal)).resolves.toEqual({file,entity,honey_id})
  expect(requests.map(({op,args})=>({op,args}))).toEqual([
    {op:'query',args:{...pin,request:{op:'select',relation:'R04',args:[null,entity],limit:2}}},
    {op:'explain',args:{...pin,subject:{relation:'R04',args:[file,entity]},view:'summary'}},
  ])
})

// Bypass the generated schema here to check the helper's own pin and
// subject checks even when the caller supplies a different Service.
function fixture(query:unknown,explain:unknown=explained){
  const ops:string[]=[]
  const service={async call(op:string):Promise<unknown>{
    ops.push(op)
    return op==='query'?query:explain
  }} as Service
  return {ops,read:(id=entity)=>positionHoney(service,pin,id,new AbortController().signal)}
}

test('rejects invalid position ids before reading and never explains an absent file',async()=>{
  const {ops,read}=fixture({...pin,result:{...select,rows:[]}})
  for(const id of ['','01','-1','1.0','1e3',' 7']){
    await expect(read(id)).rejects.toMatchObject({code:'BAD_QUERY'})
  }
  expect(ops).toEqual([])
  await expect(read()).rejects.toMatchObject({code:'BAD_SOURCE'})
  expect(ops).toEqual(['query'])
})

test('ambiguous, incomplete, unpinned and misbound rows cannot trigger an explanation',async()=>{
  for(const query of [
    {...selected,workspace:'other'},{...selected,release:'old'},
    {...pin,result:{op:'ask',member:true}},
    {...pin,result:{...select,next_cursor:'more'}},
    {...pin,result:{...select,next_cursor:undefined}},
    ...[[[file,entity],['2',entity]],[[file,entity],[file,entity]],[[file]],[[file,entity,'7']],
      [[file,file]],[['01',entity]],[[1,entity]]].map(rows=>({...pin,result:{...select,rows}})),
  ]){
    const {ops,read}=fixture(query)
    await expect(read()).rejects.toMatchObject({code:'BAD_FRAME'})
    expect(ops).toEqual(['query'])
  }
})

test('requires a positive exact R04 summary and canonical honey handle',async()=>{
  for(const reply of [
    {...explained,workspace:'other'},{...explained,release:'old'},{...explained,rule_version:'triai/2'},
    ...[{view:'replay'},{member:false},{member:1},{relation:'R18'},{args:[entity,file]},
      {args:[file,file]},{args:[entity,entity]},{args:[file,entity,'3']},
      ...['A'.repeat(64),'g'.repeat(64),'0'.repeat(63),'0'.repeat(65),[honey_id]].map(honey_id=>({honey_id})),
    ].map(patch=>({...explained,result:{...summary,...patch}})),
  ]){
    const {ops,read}=fixture(selected,reply)
    await expect(read()).rejects.toMatchObject({code:'BAD_FRAME'})
    expect(ops).toEqual(['query','explain'])
  }
})

test.each(['before','query','explain'])('cancellation at %s suppresses any late result',async stage=>{
  const controller=new AbortController()
  const ops:string[]=[]
  const service={async call(op:string):Promise<unknown>{
    ops.push(op)
    if(op===stage)controller.abort()
    return op==='query'?selected:explained
  }} as Service
  if(stage==='before')controller.abort()
  await expect(positionHoney(service,pin,entity,controller.signal)).rejects.toMatchObject({code:'CANCELLED'})
  expect(ops).toEqual(stage==='before'?[]:stage==='query'?['query']:['query','explain'])
})
