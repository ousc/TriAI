import {act,cleanup,renderHook} from '@testing-library/react'
import {afterEach,expect,test,vi} from 'vitest'
import type {NativeEvent} from './native'
import {useSlotSource} from './slotSource'

afterEach(()=>{cleanup();vi.unstubAllGlobals()})
const scope={workspace:'w',release:'a'}
const binding={...scope,relation:'R18',rule_version:'triai/1',member:true,
  args:['257','258','259'],honey_id:'af'.repeat(32)}
const subject={...scope,target:'257',site:'258',callee:'259',honey_id:binding.honey_id}
const response={...subject,offset:'72',chunk:btoa('lookup')}
const signal=new AbortController().signal
function install(){
  const listeners=new Set<(event:NativeEvent)=>void>()
  const resets=new Set<()=>void>()
  const callSource=vi.fn<(s:typeof subject)=>Promise<unknown>>().mockResolvedValue(response)
  const bridge={protocol:1,workspace:'w',generation:'g',send:vi.fn(),cancel:vi.fn(),callSource,
    subscribe(fn:(event:NativeEvent)=>void){listeners.add(fn);return ()=>listeners.delete(fn)},
    subscribePositionReset(fn:()=>void){resets.add(fn);return ()=>resets.delete(fn)}}
  vi.stubGlobal('triAI',bridge)
  return {bridge,callSource,listeners,resets,reset:()=>act(()=>{resets.forEach(fn=>fn())})}
}
const start=()=>renderHook(useSlotSource,{initialProps:scope,reactStrictMode:true})

test('requires an exclusive, resettable private call capability',()=>{
  const {bridge}=install()
  for(const patch of [{protocol:2},{workspace:'other'},{generation:''},{subscribe:undefined},
    {callSource:undefined},{positionSource:vi.fn()},{subscribePositionReset:undefined}]){
    vi.stubGlobal('triAI',{...bridge,...patch})
    const hook=start()
    expect(hook.result.current).toBeUndefined()
    hook.unmount()
  }
  expect(bridge.callSource).not.toHaveBeenCalled()
  expect(bridge.send).not.toHaveBeenCalled()
})

test('maps the R18 target, site and callee into exactly six private fields',async()=>{
  const {bridge,callSource}=install()
  const {result,rerender}=start()
  const source=result.current!
  expect(source.repository).toBe('root')
  const row={...binding,args:[...binding.args],scope:'发布 a',support:[]}
  const request=source.read(row,signal)
  row.args[0]='0'
  await expect(request).resolves.toEqual({text:'lookup',offset:'72'})
  expect(callSource.mock.calls).toEqual([[subject]])
  expect(bridge.send).not.toHaveBeenCalled()
  rerender({...scope})
  expect(result.current).toBe(source)
  rerender({...scope,release:'b'})
  expect(source.grant.aborted).toBe(true)
  await expect(source.read(binding,signal)).rejects.toThrow('FORBIDDEN')
  await expect(result.current!.read(binding,signal)).rejects.toThrow('BAD_FRAME')
  expect(callSource).toHaveBeenCalledOnce()
})

test('rejects mismatched or invalid bindings before touching the bridge',async()=>{
  const {callSource}=install()
  const {result}=start()
  for(const patch of [{workspace:'z'},{release:'b'},{relation:'R04'},{rule_version:'triai/2'},
    {member:false},{honey_id:'A'.repeat(64)},{honey_id:'a'.repeat(63)},{args:['0','1']},
    {args:['1'.repeat(129),'1','2']},{args:['1','02','3']},{args:['1','2','-3']}]){
    await expect(result.current!.read({...binding,...patch},signal)).rejects.toThrow('BAD_FRAME')
  }
  await expect(result.current!.read(binding,AbortSignal.abort())).rejects.toThrow('CANCELLED')
  expect(callSource).not.toHaveBeenCalled()
})

test('only accepts the bound eight-field response and exact archive bytes',async()=>{
  const {callSource}=install()
  const {result}=start()
  for(const patch of [{workspace:'x'},{release:'old'},{honey_id:'b'.repeat(64)},{target:'1'},
    {site:'0'},{callee:'1'},{caller:'257'},{repository:'root'},{args:binding.args},{[Symbol()]:1},
    {offset:'00'},{offset:'18446744073709551615'},{offset:String(Number.MAX_SAFE_INTEGER)},
    {chunk:'YR=='},{chunk:'/w=='},
    {chunk:btoa('x'.repeat(65537))}]){
    callSource.mockResolvedValueOnce({...response,...patch})
    await expect(result.current!.read(binding,signal)).rejects.toThrow('BAD_FRAME')
  }
  for(const code of ['BAD_SOURCE','BUSY','BAD_FRAME']){
    callSource.mockRejectedValueOnce(new Error(code))
    await expect(result.current!.read(binding,signal)).rejects.toThrow(code)
  }
  callSource.mockRejectedValueOnce(new Error('/private/path'))
  await expect(result.current!.read(binding,signal)).rejects.toThrow(/^UNAVAILABLE$/)
})

test('reset removes previously displayed bytes once and keeps retries manual',async()=>{
  const {reset,callSource}=install()
  const {result}=start()
  const first=result.current!
  reset()
  expect(result.current).toBe(first)
  await first.read(binding,signal)
  reset()
  expect(first.grant.aborted).toBe(true)
  const next=result.current!
  expect(next).not.toBe(first)
  reset()
  expect(result.current).toBe(next)
  expect(callSource).toHaveBeenCalledOnce()
  await expect(next.read(binding,signal)).resolves.toEqual({text:'lookup',offset:'72'})
  callSource.mockRejectedValueOnce(new Error('FORBIDDEN'))
  await expect(next.read(binding,signal)).rejects.toThrow('FORBIDDEN')
  reset()
  await expect(result.current!.read(binding,signal)).rejects.toThrow('FORBIDDEN')
  expect(callSource).toHaveBeenCalledTimes(3)
})

test.each(['reset','cancel','revoked','unmount','pagehide','replacement','generation'])(
  'late bytes cannot escape after %s',async cause=>{
    const {bridge,callSource,listeners,resets,reset}=install()
    const {result,unmount}=start()
    const source=result.current!
    const controller=new AbortController()
    let finish!:()=>void
    callSource.mockImplementationOnce(()=>new Promise(resolve=>{finish=()=>resolve(response)}))
    const pending=source.read(binding,controller.signal)
    if(cause==='reset')reset()
    if(cause==='cancel')controller.abort()
    if(cause==='revoked')act(()=>{listeners.forEach(fn=>fn('revoked'))})
    if(cause==='pagehide')act(()=>{window.dispatchEvent(new Event('pagehide'))})
    if(cause==='unmount')unmount()
    if(cause==='replacement'){install();finish()}
    if(cause==='generation'){bridge.generation='next';finish()}
    const code=cause==='cancel'?'CANCELLED':cause==='reset'?'UNAVAILABLE':'FORBIDDEN'
    await expect(pending).rejects.toThrow(code)
    finish()
    reset()
    if(code==='FORBIDDEN')await expect(source.read(binding,signal)).rejects.toThrow(code)
    expect(callSource).toHaveBeenCalledOnce()
    if(cause!=='unmount')unmount()
    expect(listeners.size).toBe(0)
    expect(resets.size).toBe(0)
  })
