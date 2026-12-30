import {act,cleanup,fireEvent,render,screen,waitFor} from '@testing-library/react'
import {afterEach,expect,test,vi} from 'vitest'
import {DesktopApp} from '../App'
import {navigate,parseRoute} from '../navigation/routes'
import {nativeSession,type NativeBridge,type NativeEvent} from './native'
import type {Frame} from './contracts'

afterEach(()=>{cleanup();vi.unstubAllGlobals();history.replaceState(null,'','/')})
const scope={workspace:'工作区',release:'old'}
const context={...scope,targets:['7'],snapshots:['3'],changes:[],rule_version:'triai/1'}
function setup(send:NativeBridge['send']) {
  const listeners=new Set<(event:NativeEvent)=>void>()
  const bridge:NativeBridge={workspace:scope.workspace,generation:'g',protocol:1,send,cancel:vi.fn(async()=>{}),
    subscribe(listener){listeners.add(listener);return ()=>listeners.delete(listener)}}
  vi.stubGlobal('triAI',bridge)
  return {bridge,listeners,emit:(event:NativeEvent)=>act(()=>listeners.forEach(fn=>fn(event)))}
}
test('native reads preserve the pinned route, restore search, and terminate a revoked grant',async()=>{
  const frames:Frame[]=[]
  const {listeners,emit}=setup(async frame=>{
    frames.push(frame)
    const {id,op}=frame
    if (op==='context') return {id,result:context}
    const items=op==='search'?[{entity:'13',label:'record',kind:'function',score:1,source:'exact'}]:
      [{reference:'14',honey_id:'8'}]
    return {id,result:{...scope,coverage:'complete',next_cursor:null,items}}
  })
  const view=render(<DesktopApp/>)
  fireEvent.click(await screen.findByText('搜索代码'))
  fireEvent.change(await screen.findByLabelText('检索内容'),{target:{value:'secret'}})
  fireEvent.click(screen.getByText('精确搜索'))
  await screen.findByText('查找引用')
  expect(location.hash).not.toContain('secret')
  emit('disconnected')
  expect(screen.queryByText('查找引用')).toBeNull()
  emit('connected')
  fireEvent.click(await screen.findByText('查找引用'))
  await screen.findByText('查看蜜 8')
  expect(parseRoute(location.hash)?.context).toEqual(scope)
  expect(frames[0].args).toEqual({workspace:scope.workspace})
  for (const frame of frames.slice(1)) expect(frame.args).toMatchObject(scope)
  expect(new Set(frames.map(frame=>frame.id)).size).toBe(frames.length)
  expect(listeners.size).toBe(1)
  emit('revoked')
  emit('connected')
  act(()=>navigate({page:'search',context:scope}))
  expect(screen.getByRole('alert').textContent).toContain('已撤销')
  expect(screen.queryByLabelText('检索内容')).toBeNull()
  view.unmount()
  expect(listeners.size).toBe(0)
})
test('unauthorized deep links never leave the window, no initial release is not an expired link',async()=>{
  const send=vi.fn(async ({id}:Frame)=>({id,error:'NO_RELEASE'}))
  setup(send)
  navigate({page:'overview',context:{...scope,workspace:'other'}})
  render(<DesktopApp/>)
  await screen.findByRole('alert')
  expect(send).not.toHaveBeenCalled()
  act(()=>navigate({page:'overview'}))
  await screen.findByText('检查首个发布')
  act(()=>navigate({page:'overview',context:scope}))
  await screen.findByText(/指定发布不可用/)
  expect(screen.queryByText('检查首个发布')).toBeNull()
  expect(send.mock.calls.map(([frame])=>frame.args)).toEqual([{workspace:scope.workspace},scope])
})
test('a retired native connection cancels once and discards its response even after reconnect',async()=>{
  let finish!:(reply:unknown)=>void
  const send=vi.fn((_frame:Frame)=>new Promise<unknown>(resolve=>{finish=resolve}))
  const {bridge,emit}=setup(send)
  const session=nativeSession(bridge)
  const pending=session.service.call('context',scope)
  const {id}=send.mock.calls[0][0]
  emit('disconnected')
  emit('connected')
  finish({id,result:context})
  await expect(pending).rejects.toThrow('UNAVAILABLE')
  await waitFor(()=>expect(bridge.cancel).toHaveBeenCalledWith(id))
  expect(bridge.cancel).toHaveBeenCalledOnce()
  session.close()
})

test('a call and its explanation use the original target and release',async()=>{
  const send=vi.fn(async ({id,op}:Frame)=>{
    if (op==='context') return {id,result:context}
    if (op==='calls') return {id,result:{...scope,coverage:'partial',next_cursor:null,
      items:[{caller:'15',callee:'21',site:'34',honey_id:'e'}]}}
    return {id,result:{...scope,rule_version:'triai/1',result:{
      view:'summary',relation:'R11',args:['1','2','3'],honey_id:'e',member:true,
    }}}
  })
  setup(send)
  navigate({page:'calls',context:scope,selection:'15'})
  render(<DesktopApp/>)
  fireEvent.click(await screen.findByText('查看蜜 e'))
  await screen.findByText('关系成立')
  expect(send.mock.calls.map(([frame])=>frame.args)).toEqual([
    scope,{...scope,target:'7',symbol:'15',direction:'outgoing',scope:'direct'},
    {...scope,subject:{honey_id:'e'},view:'summary'},
  ])
})

test('page teardown drops only its listener and restores a single reader on cached reopen',async()=>{
  const send=vi.fn(async ({id}:Frame)=>({id,result:context}))
  const {listeners}=setup(send)
  navigate({page:'overview',context:scope})
  const view=render(<DesktopApp/>)
  await screen.findByText('搜索代码')
  expect(listeners.size).toBe(1)
  act(()=>{window.dispatchEvent(new Event('pagehide'))})
  expect(listeners.size).toBe(0)
  expect(screen.queryByText('搜索代码')).toBeNull()
  act(()=>{window.dispatchEvent(Object.assign(new Event('pageshow'),{persisted:true}))})
  await screen.findByText('搜索代码')
  expect(listeners.size).toBe(1)
  expect(send.mock.calls.map(([frame])=>frame.args)).toEqual([scope,scope])
  expect(send.mock.calls[0][0].id).not.toBe(send.mock.calls[1][0].id)
  for (const [frame] of send.mock.calls) expect(frame.id).toMatch(/^[1-9][0-9]{0,119}$/)
  view.unmount()
  expect(listeners.size).toBe(0)
})

test('published relation views use select and explain on the pinned connection, including review and tasks',async()=>{
  const rows:Record<string,string[]>={R01:['256','257','258'],R48:['9','1','2'],R64:['9','88','3'],R76:['2','99','1']}
  const send=vi.fn(async (frame:Frame)=>{
    const {id}=frame
    if(frame.op==='context') return {id,result:{...context,changes:['9']}}
    if(frame.op==='query'&&frame.args.request.op==='select') {
      const {relation}=frame.args.request
      return {id,result:{...scope,result:{op:'select',rows:[rows[relation]],next_cursor:null}}}
    }
    if(frame.op==='explain') return {id,result:{...scope,rule_version:'triai/1',result:{
      view:'summary',relation:'R76',args:rows.R76,honey_id:'task-evidence',member:true,
    }}}
    return {id,error:'BAD_QUERY'}
  })
  setup(send)
  navigate({page:'repositories',context:scope})
  render(<DesktopApp/>)
  await screen.findByText('258')
  const nav=screen.getByRole('navigation',{name:'工作区功能'})
  expect(Array.from(nav.querySelectorAll('button'),button=>button.dataset.workspacePage))
    .toEqual(['overview','repositories','search','integrations','settings'])
  fireEvent.click(screen.getByRole('button',{name:'命令面板'}))
  fireEvent.click(await screen.findByRole('option',{name:'版本差异'}))
  fireEvent.click(await screen.findByText('复核文档'))
  await screen.findByText('88')
  expect(parseRoute(location.hash)).toEqual({page:'review',context:scope,selection:'9'})
  expect(send.mock.calls.at(-1)?.[0].args).toMatchObject({...scope,request:{relation:'R64',args:['9',null,null]}})
  fireEvent.click(screen.getByRole('button',{name:'命令面板'}))
  fireEvent.click(await screen.findByRole('option',{name:'任务'}))
  await screen.findByText('完成无结果')
  expect(screen.queryByText('取消任务')).toBeNull()
  fireEvent.click(screen.getByText('查看蜜'))
  await screen.findByText('关系成立')
  expect(send.mock.calls.filter(([frame])=>frame.op==='context').map(([frame])=>frame.args)).toEqual([scope])
  expect(send.mock.calls.slice(-2).map(([frame])=>frame.op)).toEqual(['explain','explain'])
  expect(send.mock.calls.at(-2)?.[0].args).toEqual({...scope,subject:{relation:'R76',args:rows.R76},view:'summary'})
  expect(send.mock.calls.at(-1)?.[0].args).toEqual({...scope,subject:{honey_id:'task-evidence'},view:'summary'})
})

test('client templates and local preferences have no management or status calls',async()=>{
  const send=vi.fn(async ({id}:Frame)=>({id,result:context}))
  setup(send)
  navigate({page:'integrations',context:scope})
  render(<DesktopApp/>)
  fireEvent.click(await screen.findByRole('button',{name:'Claude Code'}))
  expect(screen.getByRole('button',{name:'Claude Code',pressed:true})).toBeTruthy()
  expect(screen.getByText('MCP · .mcp.json')).toBeTruthy()
  expect(screen.queryByText(/握手成功/)).toBeNull()
  fireEvent.click(screen.getByRole('button',{name:'设置'}))
  fireEvent.click(await screen.findByRole('button',{name:'通知与外观'}))
  await screen.findByLabelText('放大正文')
  expect(screen.queryByText('撤销工作区授权')).toBeNull()
  expect(send.mock.calls.map(([frame])=>[frame.op,frame.args])).toEqual([['context',scope]])
})

test('manual trace keeps opaque event IDs and marks incomplete paths',async()=>{
  const send=vi.fn(async ({id,op}:Frame)=>op==='context'?{id,result:context}:
    {id,result:{...scope,items:[{relation:'R82',write:'2',object:'3',honey_id:'trace'}],coverage:'partial',next_cursor:null}})
  setup(send)
  navigate({page:'calls',context:scope})
  render(<DesktopApp/>)
  fireEvent.change(await screen.findByLabelText('运行批次'),{target:{value:'90071992547409931234'}})
  fireEvent.change(screen.getByLabelText('发送事件'),{target:{value:'1'}})
  fireEvent.click(screen.getByText('追踪写入'))
  await screen.findByText(/双端已观测，链路缺失/)
  expect(send.mock.calls.at(-1)?.[0].args).toEqual({...scope,run:'90071992547409931234',send:'1'})
})

test('starting without a bridge exposes each failed retry and associates the alert with its action',async()=>{
  vi.stubGlobal('triAI',undefined)
  render(<DesktopApp/>)
  const first=await screen.findByRole('alert')
  const retry=screen.getByRole('button',{name:'重试'})
  expect(retry.getAttribute('aria-describedby')).toBe(first.id)
  expect(first.id).not.toBe('')
  fireEvent.click(retry)
  const second=await screen.findByRole('alert')
  expect(first.isConnected).toBe(false)
  expect(second.textContent).toBe('本机服务不可用。')
  expect(screen.getByRole('button',{name:'重试'}).getAttribute('aria-describedby')).toBe(second.id)
})

test('reconnection is announced once only after the pinned release is confirmed and cleared on revoke',async()=>{
  let reply!:(payload:object)=>void
  const checks:Frame[]=[]
  const {emit}=setup(async frame=>{
    checks.push(frame)
    if(checks.length===1)return {id:frame.id,result:context}
    return new Promise(resolve=>{reply=payload=>resolve({id:frame.id,...payload})})
  })
  navigate({page:'overview',context:scope})
  render(<DesktopApp/>)
  await screen.findByText('搜索代码')
  emit('disconnected')
  expect(screen.getByRole('alert').textContent).toContain('连接中断')
  emit('connected')
  const note='连接已恢复，已核对当前发布。'
  expect(screen.queryByText(note)).toBeNull()
  expect(screen.getByRole('status',{name:/正在核对工作区/})).toBeTruthy()
  await waitFor(()=>expect(checks).toHaveLength(2))
  await act(async()=>reply({error:'NO_RELEASE'}))
  expect(screen.queryByText(note)).toBeNull()
  expect(screen.getByRole('alert').textContent).toContain('指定发布不可用')
  fireEvent.click(screen.getByRole('button',{name:'重试'}))
  expect(screen.queryByRole('alert')).toBeNull()
  expect(screen.queryByText(note)).toBeNull()
  await waitFor(()=>expect(checks).toHaveLength(3))
  await act(async()=>reply({result:context}))
  const live=await screen.findByText(note)
  expect(live.getAttribute('aria-live')).toBe('polite')
  expect(live.getAttribute('aria-atomic')).toBe('true')
  emit('connected')
  expect(screen.getByText(note)).toBe(live)
  act(()=>navigate({page:'search',context:scope}))
  await screen.findByLabelText('检索内容')
  expect(checks.map(frame=>[frame.op,frame.args])).toEqual(Array(3).fill(['context',scope]))
  expect(screen.queryByText(note)).toBeNull()
  expect(screen.getByText('已打开搜索')).toBeTruthy()
  emit('revoked')
  expect(screen.queryByText('已打开搜索')).toBeNull()
  expect(screen.getByRole('alert').textContent).toContain('工作区授权已撤销')
  expect(screen.queryByRole('button')).toBeNull()
})

test('manual retry describes a successful context check without repeating query content',async()=>{
  let count=0
  setup(async ({id})=>++count===1?{id,error:'BUSY'}:{id,result:context})
  navigate({page:'overview',context:scope})
  render(<DesktopApp/>)
  const alert=await screen.findByRole('alert')
  expect(alert.textContent).toContain('本机服务繁忙')
  fireEvent.click(screen.getByRole('button',{name:'重试'}))
  const status=await screen.findByText('重试成功，已核对当前发布。')
  expect(status.getAttribute('aria-live')).toBe('polite')
  expect(screen.queryByRole('alert')).toBeNull()
  expect(screen.queryByText(/连接已恢复/)).toBeNull()
})
