import { cleanup,fireEvent,render,screen,waitFor } from '@testing-library/react'
import { afterEach,expect,test,vi } from 'vitest'
import { CallHierarchy,type CallHost,type CallEdge } from './CallHierarchy'
import { CallInspector } from './CallInspector'
import { EventTimeline,type TimedEvent } from './EventTimeline'
import { CoverageDetail,type Coverage } from './CoverageDetail'
import { parseRoute } from '../../navigation/routes'

afterEach(()=>{cleanup();history.replaceState(null,'','/')})
const context = {workspace:'w',release:'r'}
function edge(caller:string,callee:string,site:string):CallEdge {
  return {caller,callee,site,honey_id:'h'+site,hop:{name:callee,repository:'bus',commit:'cd1',
    location:'read:12',target:'t1',events:[],implementations:[]}}
}
function click(label:string) { fireEvent.click(screen.getByRole('button',{name:label})) }

test('loads visible branches only, retains both diamond paths and links recursion to the ancestor',async ()=>{
  const read = vi.fn<CallHost['read']>(async input=>{
    const first = input.symbol==='root' && !input.cursor && input.direction==='outgoing'
    const items = input.direction==='incoming'?[edge('owner','root','owner:1')]:
      first?[edge('root','left','L'),edge('root','right','R'),edge('root','root','self')]:
      input.cursor?[edge('root','left','L2')]:[edge(input.symbol,'shared','nested')]
    return {...context,items,coverage:'partial',next_cursor:first?'tail':null}
  })
  render(<CallHierarchy context={context} host={{roots:()=>[{target:'t1',name:'root',symbol:'root'}],read}}/>)
  await screen.findByText('调用覆盖不足')
  expect(read).toHaveBeenCalledTimes(1)
  click('递归至 root')
  expect(document.activeElement).toBe(screen.getByRole('button',{name:'root · t1'}))
  click('展开 left')
  click('展开 right')
  await waitFor(()=>expect(screen.getAllByLabelText('展开 shared')).toHaveLength(2))
  click('更多调用')
  await screen.findByText('L2 · t1')
  expect(read.mock.calls[3][0]).toMatchObject({cursor:'tail',direction:'outgoing',symbol:'root'})
  click('调用方')
  await screen.findByText('owner:1 · t1')
  expect(read.mock.calls.at(-1)?.[0]).toMatchObject({direction:'incoming',scope:'direct'})
  expect(screen.queryByText('无调用方')).toBeNull()
})
test('protocol candidates remain possible without a recording and revisions stay separate',()=>{
  const hop = {...edge('a','b','s').hop,protocol:{source:'send',destination:'receive',condition:'EVENT'},
    implementations:[{declaration:'A',location:'one.rs'},{declaration:'B',location:'two.rs'}]}
  const ui = render(<CallInspector context={context} hop={hop} honey="h"/>)
  expect(screen.getByText('A · one.rs')).toBeTruthy()
  expect(screen.getByText('B · two.rs')).toBeTruthy()
  expect(screen.getByText('候选协议路径')).toBeTruthy()
  expect(screen.getByText('暂无运行事件')).toBeTruthy()
  expect(screen.queryByText(/已观测/)).toBeNull()
  ui.rerender(<CallInspector context={context} hop={{...hop,commit:'cd2'}} honey="h"/>)
  expect(screen.getByText(/cd2/)).toBeTruthy()
  expect(screen.queryByText(/cd1/)).toBeNull()
})
const report:Coverage = {deployment:'lab',generation:'9',attempt:'1',groups:['g1'],state:'1',
  chain:{kind:'gap',send:'e1',write:'e2'}}
const event:TimedEvent = {
  id:'e1',name:'发送',run:'batch',clock:'system',process:'p',thread:'t',honey:'one',
  start:'90071992547409930',end:'90071992547409950',coverage:report,
}
const instant = {...event,id:'e2',name:'写入',honey:'two',start:'90071992547409931',end:'90071992547409931'}
test('overlapping and zero-width events remain keyboard accessible; clocks stay independent',()=>{
  render(<EventTimeline context={context} events={[event,instant,{...instant,id:'foreign',clock:'device'}]}/>)
  expect(screen.getAllByText(/批次 batch · 时钟/)).toHaveLength(2)
  const first = screen.getByRole('button',{name:'发送 · e1 · 20 ns'})
  fireEvent.keyDown(first,{key:'ArrowDown'})
  expect(document.activeElement).toBe(screen.getByRole('button',{name:'写入 · e2 · 0 ns'}))
  expect(screen.getByText('双端已观测，链路缺失')).toBeTruthy()
  fireEvent.click(screen.getAllByText('放大')[0])
  expect(screen.getByText('+10 ns')).toBeTruthy()
  click('定位发送')
  expect(screen.getByText('选中事件 · 发送 · e1')).toBeTruthy()
  click('查看运行蜜')
  expect(parseRoute(location.hash)).toEqual({page:'honey',context,selection:'one'})
})
test('missing or different-generation endpoints cannot establish gaps or observed chains',()=>{
  const ui = render(<EventTimeline context={context} events={[event]}/>)
  click('发送 · e1 · 20 ns')
  expect(screen.getByText('端点或关联依据不足')).toBeTruthy()
  ui.rerender(<EventTimeline context={context} events={[event,{...instant,coverage:{...report,generation:'10'}}]}/>)
  expect(screen.queryByText(/链路缺失/)).toBeNull()
})
test('coverage is tri-state and a positive chain offers both endpoints',()=>{
  const locate = vi.fn()
  const ui = render(<CoverageDetail report={{...report,state:'2',chain:{kind:'unknown'}}} locate={locate}/>)
  expect(screen.getByText(/覆盖不足/)).toBeTruthy()
  expect(screen.queryByText(/未发生/)).toBeNull()
  ui.rerender(<CoverageDetail report={{...report,state:'0',chain:{kind:'unknown'}}} locate={locate}/>)
  expect(screen.getByText(/完整覆盖，未发生/)).toBeTruthy()
  ui.rerender(<CoverageDetail report={{...report,chain:{kind:'observed',send:'e1',write:'e2'}}} locate={locate}/>)
  expect(screen.getByText('采集 · 已观测')).toBeTruthy()
  expect(screen.getByText('链路已观测')).toBeTruthy()
  click('定位写入')
  expect(locate).toHaveBeenCalledWith('e2')
})
