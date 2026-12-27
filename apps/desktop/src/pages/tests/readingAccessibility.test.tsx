import { act, cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import { afterEach, expect, test, vi } from 'vitest'
import { App,DesktopApp } from '../../App'
import type {NativeBridge} from '../../api/native'
import { navigate, parseRoute, useRoute } from '../../navigation/routes'
import { CallHierarchy, type CallHost } from '../calls/CallHierarchy'
import { EventTimeline, type TimedEvent } from '../calls/EventTimeline'
import { ComparePage, type CompareHost, type Difference } from '../compare/ComparePage'
import { ReadingScope } from '../reading'
import { HoneyPage, type HoneyHost } from '../honey/HoneyPage'

afterEach(()=>{cleanup();vi.unstubAllGlobals();history.replaceState(null,'','/')})
const context={workspace:'w',release:'old'}
function key(button:HTMLElement,key:string,isComposing=false) {
  button.focus()
  // jsdom does not perform the UA's default Enter activation.
  const allowDefault=fireEvent.keyDown(button,{key,isComposing})
  if (allowDefault && key==='Enter' && !isComposing) fireEvent.click(button,{detail:0})
}
test('horizontal traversal expands, descends, returns to parent and collapses without handling composition',async()=>{
  const host:CallHost={
    roots:()=>[{name:'入口',target:'T',symbol:'A'}],
    async read(q) {
      const next=q.symbol==='A'?'B':'C'
      return {...context,coverage:'complete',next_cursor:null,items:[{
        caller:q.symbol,callee:next,site:'site-'+next,honey_id:next,
        hop:{target:'T',name:next,repository:'core',commit:'c1',location:'a:1',events:[],implementations:[]},
      }]}
    },
  }
  render(<CallHierarchy host={host} context={context}/>)
  const first=await screen.findByRole('button',{name:/^B .*site-B/})
  const root=screen.getByRole('button',{name:'入口 · T'})
  key(root,'ArrowRight')
  expect(document.activeElement).toBe(first)
  key(first,'ArrowRight',true)
  expect(first.getAttribute('aria-expanded')).toBe('false')
  key(first,'ArrowRight')
  const child=await screen.findByRole('button',{name:/^C .*site-C/})
  key(first,'ArrowRight')
  expect(document.activeElement).toBe(child)
  key(child,'ArrowLeft')
  expect(document.activeElement).toBe(first)
  key(first,'ArrowLeft')
  expect(screen.queryByText('site-C · T')).toBeNull()
  key(first,'ArrowLeft')
  expect(document.activeElement).toBe(root)
})

test('arrow keys and time-list alternative preserve event identity and raw nanoseconds',()=>{
  const event:TimedEvent={id:'a',run:'run',clock:'clock',name:'发出',process:'P',thread:'1',honey:'h',
    start:'90071992547409991',end:'90071992547409993'}
  render(<EventTimeline context={context} events={[event,{...event,id:'b',thread:'2',name:'收到'}]}/>)
  const first=screen.getByRole('button',{name:'发出 · a · 2 ns'})
  key(first,'ArrowDown',true)
  expect(document.activeElement).toBe(first)
  key(first,'ArrowDown')
  const second=screen.getByRole('button',{name:'收到 · b · 2 ns'})
  expect(document.activeElement).toBe(second)
  expect(screen.getByText('选中事件 · 收到 · b')).toBeTruthy()
  key(second,'ArrowUp')
  expect(document.activeElement).toBe(first)
  key(screen.getByRole('button',{name:'按文本读取事件'}),'Enter')
  const alternative=within(screen.getByRole('region',{name:'按文本读取事件'}))
  const events=alternative.getAllByRole('button',{name:/90071992547409991 到 90071992547409993 ns/})
  key(events[0],'ArrowDown')
  expect(document.activeElement).toBe(events[1])
  key(events[1],'Enter')
  expect(screen.getByText('选中事件 · 收到 · b')).toBeTruthy()
})

const value={value:'重复文本',honey:'h'}
const row:Difference={id:'a',repository:'lib',symbol:'send',relation:'调用',status:'changed',
  before:value,after:value,continuity:[]}
const compare:CompareHost={
  releases:()=>['old','new'],
  read:async input=>({...input,coverage:'complete',next_cursor:null,differences:[
    row,{...row,id:'b',relation:'约束',status:'added',before:null},
  ]}),
}
const anchor={kind:'code' as const,object:'o',revision:'v',location:'send.rs',start:'0',end:'4'}
const honey:HoneyHost={
  explain:async ({workspace,release})=>({workspace,release,rule_version:'triai/1',relation:'R01',args:['1','2','3'],
    honey_id:'h',scope:'target',member:true,support:[{label:'原始位置',anchor}],against:[],tables:[],premises:[]}),
  archive:{grant:new AbortController().signal,read:async ({workspace,release})=>({workspace,release,honey_id:'h',
    object:'o',revision:'v',size:'4',offset:'0',bytes:new TextEncoder().encode('send'),more:false})},
}
function Reader() {
  const route=useRoute()!
  return <ReadingScope release={route.context!.release}>
    {route.page==='compare'?<ComparePage context={context} host={compare}/>:
      <HoneyPage context={route.context!} subject={{honey_id:route.selection!}} host={honey}/>}
  </ReadingScope>
}

test('text identifies changes, sparse matrix navigation returns to the precise row despite identical values and handles',async()=>{
  navigate({page:'compare',context})
  render(<Reader/>)
  const first=await screen.findByRole('button',{name:'调用 · 基线 old · 重复文本'})
  expect(document.getElementById(first.getAttribute('aria-describedby')!)?.textContent).toBe('变更')
  expect(screen.getByText('新增')).toBeTruthy()
  expect(screen.getByText('变更')).toBeTruthy()
  key(first,'ArrowRight',true)
  expect(document.activeElement).toBe(first)
  key(first,'ArrowRight')
  const right=screen.getByRole('button',{name:'调用 · 目标 new · 重复文本'})
  expect(document.activeElement).toBe(right)
  key(right,'ArrowDown')
  const last=screen.getByRole('button',{name:'约束 · 目标 new · 重复文本'})
  expect(document.getElementById(last.getAttribute('aria-describedby')!)?.textContent).toBe('新增')
  expect(document.activeElement).toBe(last)
  key(last,'ArrowLeft')
  expect(document.activeElement).toBe(last)
  key(last,'Enter')
  expect(parseRoute(location.hash)).toEqual({page:'honey',context:{workspace:'w',release:'new'},selection:'h'})
  key(await screen.findByRole('button',{name:'查看原文'}),'Enter')
  await screen.findByText('send')
  act(()=>history.back())
  await waitFor(()=>expect(document.activeElement).toBe(screen.getByRole('button',{name:'约束 · 目标 new · 重复文本'})))
})

test('App restores an offscreen second-page cell after reading authorized source, including IME and Escape',async()=>{
  const reads:Array<string|undefined>=[]
  const host:CompareHost={...compare,async read(input){
    reads.push(input.cursor)
    const differences=input.cursor?[{...row,id:'tail',relation:'末项',status:'added' as const,before:null}]:
      Array.from({length:40},(_,i)=>({...row,id:'r'+i,relation:'调用'+i}))
    return {...input,differences,coverage:'complete',next_cursor:input.cursor?null:'second'}
  }}
  navigate({page:'compare',context})
  render(<App resolve={async pinned=>pinned!} renderPage={route=>route.page==='compare'?
    <ComparePage context={route.context} host={host}/>:
    <HoneyPage context={route.context} host={honey} subject={{honey_id:route.selection!}}/>}/>)
  key(await screen.findByText('更多差异'),'Enter')
  await waitFor(()=>expect(screen.queryByText('正在读取差异…')).toBeNull())
  fireEvent.scroll(screen.getByLabelText('差异阅读区'),{target:{scrollTop:10000}})
  const target={name:'末项 · 目标 new · 重复文本'}
  const last=await screen.findByRole('button',target)
  last.focus()
  expect(fireEvent.keyDown(last,{key:'Enter',keyCode:229})).toBe(false)
  expect(parseRoute(location.hash)?.page).toBe('compare')
  key(last,'Enter')
  key(await screen.findByRole('button',{name:'查看原文'}),'Enter')
  const source=await screen.findByRole('region',{name:'源码原文 · send.rs'})
  expect(source.tabIndex).toBe(0)
  expect(source.querySelector('mark')?.textContent).toBe('send')
  key(source,'Escape',true)
  expect(source.isConnected).toBe(true)
  key(source,'Escape')
  expect(source.isConnected).toBe(false)
  expect(document.activeElement).toBe(screen.getByText('查看原文'))
  key(screen.getByLabelText('后退'),'Enter')
  const restored=await screen.findByRole('button',target)
  await waitFor(()=>expect(document.activeElement).toBe(restored))
  expect(reads).toEqual([undefined,'second',undefined,'second'])
})

test('native change table restores the originating action after asynchronous summary and pagination',async()=>{
  const reads:Array<string|undefined>=[]
  const record={view:'summary',relation:'R51',args:['9','15','2'],member:true,honey_id:'h'}
  const bridge:NativeBridge={workspace:'w',generation:'g',protocol:1,subscribe:()=>()=>{},cancel:async()=>{},
    async send(frame){
      const {id}=frame
      if(frame.op==='context')return {id,result:{...context,rule_version:'triai/1',targets:[],changes:['9'],snapshots:[]}}
      if(frame.op==='query'&&frame.args.request.op==='select'){
        const {cursor,relation}=frame.args.request
        if(relation==='R51')reads.push(cursor)
        return {id,result:{...context,result:{op:'select',rows:relation==='R51'?
          cursor?[record.args]:[['9','14','1']]:[['9','3','4']],next_cursor:relation==='R51'&&!cursor?'second':null}}}
      }
      if(frame.op==='explain')return {id,result:{...context,rule_version:'triai/1',result:record}}
      return {id,error:'BAD_QUERY'}
    }}
  vi.stubGlobal('triAI',bridge)
  navigate({page:'compare',context})
  render(<DesktopApp/>)
  key(await screen.findByText('主张变化'),'Enter')
  key(await screen.findByText('加载更多'),'Enter')
  await screen.findByText('依据改变')
  const [first,last]=screen.getAllByText('查看蜜')
  key(first,'ArrowDown',true)
  expect(document.activeElement).toBe(first)
  key(first,'ArrowDown')
  expect(document.activeElement).toBe(last)
  key(last,'ArrowRight')
  expect(document.activeElement).toBe(screen.getAllByText('查看影响')[1])
  key(last,'Enter')
  await screen.findByText('关系成立')
  expect(screen.queryByText('查看原文')).toBeNull()
  key(screen.getByLabelText('后退'),'Enter')
  await screen.findByText('依据改变')
  await waitFor(()=>expect(document.activeElement).toBe(screen.getAllByText('查看蜜')[1]))
  expect(reads).toEqual([undefined,'second',undefined,'second'])
})
