import {afterEach,expect,test,vi} from 'vitest'
import type {NativeEvent} from './native'
import {positionSource} from './positionSource'

afterEach(()=>{vi.unstubAllGlobals()})
const scope={workspace:'w',release:'a'}
const subject={file:'259',entity:'262',honey_id:'af'.repeat(32)}
const request={...scope,...subject}
const ack={...request,offset:'16',chunk:btoa('resolve')}
const signal=new AbortController().signal
function install(){
  const listeners=new Set<(event:NativeEvent)=>void>()
  const source=vi.fn<(req:typeof request)=>Promise<unknown>>().mockResolvedValue(ack)
  const bridge={
    protocol:1,workspace:'w',generation:'g',send:vi.fn(),cancel:vi.fn(),positionSource:source,
    subscribe(listener:(event:NativeEvent)=>void){listeners.add(listener);return ()=>listeners.delete(listener)},
  }
  vi.stubGlobal('triAI',bridge)
  return {bridge,source,listeners,read:positionSource(scope)!}
}

test('only an explicit reader capability in the matching scope offers archived bytes',()=>{
  const {bridge,source}=install()
  expect(positionSource({...scope,workspace:'other'})).toBeUndefined()
  expect(positionSource({...scope,release:'\n'})).toBeUndefined()
  for(const patch of [{positionSource:undefined},{protocol:2},{generation:''},{subscribe:null}]){
    vi.stubGlobal('triAI',{...bridge,...patch})
    expect(positionSource(scope)).toBeUndefined()
  }
  expect(source).not.toHaveBeenCalled()
  expect(bridge.send).not.toHaveBeenCalled()
})

test('requests only five pinned fields and preserves the exact UTF-8 byte range',async()=>{
  const {bridge,source,listeners}=install()
  const mutable={...scope}
  const reader=positionSource(mutable)!
  const text='\ufeff位置'
  source.mockResolvedValueOnce({...ack,chunk:btoa(String.fromCharCode(...new TextEncoder().encode(text)))})
  mutable.release='other'
  const row={...subject}
  const pending=reader(row,signal)
  row.file='other'
  expect(source.mock.calls).toEqual([[request]])
  await expect(pending).resolves.toEqual({offset:'16',text})
  expect(listeners.size).toBe(0)
  expect(bridge.send).not.toHaveBeenCalled()
  source.mockResolvedValueOnce({...ack,chunk:btoa('x'.repeat(65536))})
  expect((await reader(subject,signal)).text.length).toBe(65536)
})

test('rejects arbitrary inputs before any native invocation',async()=>{
  const {source,read}=install()
  for(const patch of [
    {path:'/tmp'},{release:'a'},{honey_id:'A'.repeat(64)},{honey_id:'a'.repeat(63)},
    {file:'1'.repeat(129)},{entity:'01'},{file:'-1'},{file:' 1'},{entity:'2.0'},
  ]){
    await expect(read({...subject,...patch},signal)).rejects.toMatchObject({code:'BAD_FRAME'})
  }
  const long=positionSource({...scope,release:'蜜'.repeat(1400)})!
  await expect(long(subject,signal)).rejects.toMatchObject({code:'BAD_FRAME'})
  await expect(read(subject,AbortSignal.abort())).rejects.toMatchObject({code:'CANCELLED'})
  expect(source).not.toHaveBeenCalled()
})

test('refuses changed bindings, invalid byte ranges, noncanonical base64 and malformed UTF-8',async()=>{
  const {source,read}=install()
  for(const patch of [
    {workspace:'other'},{release:'old'},{file:'258'},{entity:'260'},{honey_id:'a'.repeat(64)},
    {path:'/tmp'},{offset:16},{offset:'00'},{offset:'-1'},{offset:String(Number.MAX_SAFE_INTEGER)},
    ...['','YQ','YR==','YQ==\n','/w==','wA==','_w==',btoa('x'.repeat(65537))].map(chunk=>({chunk})),
  ]){
    source.mockResolvedValueOnce({...ack,...patch})
    await expect(read(subject,signal)).rejects.toMatchObject({code:'BAD_FRAME'})
  }
})

test('a scoped refusal leaves other reads available without leaking diagnostics',async()=>{
  const {source,read}=install()
  for(const code of ['BAD_SOURCE','FORBIDDEN','BUSY','BAD_FRAME']){
    source.mockRejectedValueOnce(new Error(code))
    await expect(read(subject,signal)).rejects.toMatchObject({code})
  }
  source.mockRejectedValueOnce(new Error('missing /private/atlas'))
  await expect(read(subject,signal)).rejects.toThrow(/^UNAVAILABLE$/)
  await expect(read(subject,signal)).resolves.toEqual({offset:'16',text:'resolve'})
})

test.each(['cancel','revoked','pagehide','disconnected','generation','replacement'])(
  'a late byte response is discarded on %s',async cause=>{
    const {bridge,source,read,listeners}=install()
    const controller=new AbortController()
    let finish!:()=>void
    source.mockImplementationOnce(()=>new Promise(resolve=>{finish=()=>resolve(ack)}))
    const pending=read(subject,controller.signal)
    expect(listeners.size).toBe(1)
    if(cause==='cancel')controller.abort()
    if(cause==='pagehide')window.dispatchEvent(new Event('pagehide'))
    if(cause==='revoked'||cause==='disconnected')listeners.forEach(fn=>fn(cause))
    if(cause==='generation'){bridge.generation='changed';finish()}
    if(cause==='replacement'){install();finish()}
    const code=cause==='cancel'?'CANCELLED':cause==='disconnected'?'UNAVAILABLE':'FORBIDDEN'
    await expect(pending).rejects.toMatchObject({code})
    finish()
    expect(listeners.size).toBe(0)
    if(code==='FORBIDDEN')await expect(read(subject,signal)).rejects.toMatchObject({code})
    expect(source).toHaveBeenCalledOnce()
  })
