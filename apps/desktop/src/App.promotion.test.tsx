import {StrictMode} from 'react'
import {act,cleanup,fireEvent,render,screen,waitFor} from '@testing-library/react'
import {afterEach,expect,test,vi} from 'vitest'
import {DesktopApp} from './App'
import type {NativeBridge,NativeEvent} from './api/native'
import {navigate,parseRoute} from './navigation/routes'

afterEach(()=>{
  cleanup()
  vi.unstubAllGlobals()
  history.replaceState(null,'','/')
})

const pin={workspace:'w',release:'a'}
const context={...pin,rule_version:'triai/1',targets:['7'],snapshots:['1'],changes:[]}
function reader(){
  const listeners=new Set<(event:NativeEvent)=>void>()
  const send=vi.fn<NativeBridge['send']>(async({id})=>({id,result:context}))
  const bridge:NativeBridge={protocol:1,workspace:'w',generation:'installed',send,cancel:async()=>{},
    subscribe(listener){listeners.add(listener);return ()=>listeners.delete(listener)}}
  return {bridge,send,listeners}
}

async function launch(){
  vi.stubGlobal('ResizeObserver',class{observe(){} unobserve(){} disconnect(){}})
  vi.stubGlobal('IntersectionObserver',class{observe(){} unobserve(){} disconnect(){}})
  vi.stubGlobal('matchMedia',()=>({matches:false,addEventListener(){},removeEventListener(){},addListener(){},removeListener(){}}))
  let finish!:()=>void
  const build=vi.fn(()=>new Promise(resolve=>{finish=()=>resolve({files:2,spans:2})}))
  const saved=vi.fn(async()=>({repositories:[{name:'atlas',branch:'main',commit:'a'.repeat(40)}]}))
  const pick=vi.fn()
  vi.stubGlobal('triAISetup',{pick,clear:vi.fn(),save:vi.fn(),saved,build,managedBuild:true})
  const view=render(<StrictMode><DesktopApp/></StrictMode>)
  fireEvent.click(await screen.findByRole('button',{name:'仓库'}))
  const progress=await screen.findByRole('progressbar',{name:'索引更新'})
  expect(progress.getAttribute('aria-valuetext')).toBe('atlas · 构建索引')
  expect(pick).not.toHaveBeenCalled()
  expect(build.mock.calls).toEqual([[]])
  return {view,saved,finish:()=>act(async()=>{finish()})}
}

function ready(){
  act(()=>{window.dispatchEvent(new Event('triai:reader-ready'))})
}

test.each(['before','after'])('same-window reader arrives %s the build receipt and owns the session once',async order=>{
  navigate({page:'search',context:{workspace:'unrelated',release:'old'}})
  const {view,saved,finish}=await launch()
  const {bridge,send,listeners}=reader()
  act(()=>{window.dispatchEvent(new CustomEvent('triai:reader-ready',{detail:bridge}))})
  expect(send).not.toHaveBeenCalled()
  expect(listeners.size).toBe(0)
  if(order==='after'){
    await finish()
    expect(screen.queryByRole('progressbar',{name:'索引更新'})).toBeNull()
    fireEvent.click(screen.getByRole('button',{name:/^通知/}))
    expect(await screen.findByText('索引已就绪')).toBeTruthy()
  }
  vi.stubGlobal('triAI',bridge)
  ready()
  await screen.findByText('工作区 w · 规则 triai/1')
  if(order==='before')await finish()
  expect(parseRoute(location.hash)).toEqual({page:'overview',context:pin})
  fireEvent.click(screen.getByRole('button',{name:'使用统计'}))
  fireEvent.click(await screen.findByRole('button',{name:'当前版本'}))
  expect(screen.getByText('工作区 w · 规则 triai/1')).toBeTruthy()
  expect(screen.getByText('当前可查发布 · a')).toBeTruthy()
  expect(screen.queryByText('atlas')).toBeNull()
  expect(screen.queryByText('索引已就绪')).toBeNull()
  expect(screen.queryByRole('alert')).toBeNull()
  expect(listeners.size).toBe(1)
  expect(send).toHaveBeenCalledTimes(1)
  expect(send.mock.calls[0][0]).toMatchObject({op:'context',args:{workspace:pin.workspace}})

  // The local reader supports pinned search links. The overview's search button is remote-only.
  act(()=>navigate({page:'search',context:pin}))
  const input=await screen.findByLabelText('检索内容')
  fireEvent.change(input,{target:{value:'lookup'}})
  const count=send.mock.calls.length
  ready()
  expect(screen.getByDisplayValue('lookup')).toBe(input)
  expect(send).toHaveBeenCalledTimes(count)
  expect(listeners.size).toBe(1)

  const reads=saved.mock.calls.length
  act(()=>listeners.forEach(listener=>listener('revoked')))
  const replacement=reader()
  vi.stubGlobal('triAI',replacement.bridge)
  ready()
  expect(screen.getByRole('alert').textContent).toContain('工作区授权已撤销')
  expect(screen.queryByRole('button')).toBeNull()
  expect(saved).toHaveBeenCalledTimes(reads)
  expect(replacement.send).not.toHaveBeenCalled()
  view.unmount()
  expect(listeners.size).toBe(0)
})

test.each(['pagehide','unmount'])('a retired setup ignores promotion and a late build receipt after %s',async cause=>{
  const {view,finish}=await launch()
  if(cause==='pagehide')act(()=>{window.dispatchEvent(new Event('pagehide'))})
  else view.unmount()
  const {bridge,listeners,send}=reader()
  vi.stubGlobal('triAI',bridge)
  ready()
  await finish()
  expect(listeners.size).toBe(0)
  expect(send).not.toHaveBeenCalled()
  expect(screen.queryByText('索引已就绪')).toBeNull()
  expect(screen.queryByText('工作区 w · 规则 triai/1')).toBeNull()
  expect(screen.queryByText('当前可查发布 · a')).toBeNull()
})

test('revocation while opening the context discards both pending replies',async()=>{
  const {finish}=await launch()
  const {bridge,listeners,send}=reader()
  let resolve!:()=>void
  const pending=new Promise<void>(done=>{resolve=done})
  send.mockImplementation(async({id})=>{await pending;return {id,result:context}})
  vi.stubGlobal('triAI',bridge)
  ready()
  await waitFor(()=>expect(send).toHaveBeenCalled())
  act(()=>listeners.forEach(listener=>listener('revoked')))
  await act(async()=>{resolve()})
  await finish()
  expect(screen.getByRole('alert').textContent).toContain('工作区授权已撤销')
  expect(screen.queryByText('工作区 w · 规则 triai/1')).toBeNull()
  expect(screen.queryByText('当前可查发布 · a')).toBeNull()
  expect(screen.queryByText('索引已就绪')).toBeNull()
  expect(location.hash).not.toContain('release=')
})
