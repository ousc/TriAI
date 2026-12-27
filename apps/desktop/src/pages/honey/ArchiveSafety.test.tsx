import { afterEach, expect, test, vi } from 'vitest'
import { act, cleanup, fireEvent, render, screen } from '@testing-library/react'
import { SourceViewer, type Anchor, type Archive, type Slice } from './SourceViewer'
import { ReplayPanel, type Binding, type ReplayHost, type Report } from './ReplayPanel'
afterEach(cleanup)

const context={workspace:'workspace',release:'old'}
const anchor:Anchor={kind:'runtime',object:'trace',revision:'v3',location:'原始记录',start:'1',end:'4'}
const slice:Slice={...context,honey_id:'h',object:'trace',revision:'v3',offset:'1',size:'5',
  bytes:new TextEncoder().encode('蜜'),more:true}
const source={context,honey_id:'h',anchor}
const binding:Binding={...context,honey_id:'h',rule_version:'triai/1',relation:'R03',args:['256','1','257'],member:true}
const tables=['treeOf']
const report:Report={...binding,tables,recomputed:true,comparedToRelease:true,blocks:1,integrity:'complete',differences:[]}
const pass='复算与发布一致'
const replay=()=>fireEvent.click(screen.getByText('离线回放'))
function deferred<T>(){
  let resolve!:(value:T)=>void
  const promise=new Promise<T>(done=>{resolve=done})
  return {promise,resolve}
}

test.each(['-1','01','4.0','5'])('invalid start %s blocked before requesting any object',async start=>{
  const read=vi.fn(async()=>slice)
  render(<SourceViewer {...source} anchor={{...anchor,start}} archive={{grant:new AbortController().signal,read}}/>)
  await screen.findByRole('alert')
  expect(read).not.toHaveBeenCalled()
})

test.each([
  {release:'wrong'},{workspace:'wrong'},{object:'wrong'},{revision:'wrong'},{honey_id:'wrong'},
  {size:'3'},{offset:'2'},{offset:'01'},{bytes:new Uint8Array([0xe8,0x9c,0x00])},
])('foreign or invalid source window %# never renders',async mutation=>{
  render(<SourceViewer {...source} archive={{grant:new AbortController().signal,read:async()=>({...slice,...mutation})}}/>)
  await screen.findByRole('alert')
  expect(document.querySelector('pre')).toBeNull()
})

test('offsets outside JS safe integers stay byte exact',async()=>{
  const start=2n**65n
  render(<SourceViewer {...source} anchor={{...anchor,start:String(start),end:String(start+3n)}}
    archive={{grant:new AbortController().signal,read:async()=>({...slice,offset:String(start),size:String(start+5n)})}}/>)
  await screen.findByText('展开上下文')
  expect(document.querySelector('mark')?.textContent).toBe('蜜')
})

test.each([
  {offset:'0',bytes:new TextEncoder().encode('a错b'),more:false},
  {offset:'0',size:'9',bytes:new TextEncoder().encode('a蜜b'),more:false},
  {},
])('reject replaced, resized or stationary context %#',async mutation=>{
  const archive:Archive={grant:new AbortController().signal,read:async q=>q.contextPages?{...slice,...mutation}:slice}
  render(<SourceViewer {...source} archive={archive}/>)
  fireEvent.click(await screen.findByText('展开上下文'))
  await screen.findByRole('alert')
  expect(document.querySelector('pre')).toBeNull()
})

test('switching archive removes original content before replacement and ignores late expansion',async()=>{
  const old=deferred<Slice>(), next=deferred<Slice>()
  let interrupted!:AbortSignal
  const archive:Archive={grant:new AbortController().signal,async read(q,signal){
    interrupted=signal
    return q.contextPages?old.promise:slice
  }}
  const view=render(<SourceViewer {...source} archive={archive}/>)
  fireEvent.click(await screen.findByText('展开上下文'))
  const grant=new AbortController()
  const replacement:Archive={grant:grant.signal,read:()=>next.promise}
  view.rerender(<SourceViewer {...source} archive={replacement}/>)
  expect(interrupted.aborted).toBe(true)
  expect(document.querySelector('mark')).toBeNull()
  await act(async()=>old.resolve({...slice,offset:'0',bytes:new TextEncoder().encode('a蜜b'),more:false}))
  expect(document.querySelector('mark')).toBeNull()
  act(()=>grant.abort())
  await act(async()=>next.resolve(slice))
  expect(document.querySelector('mark')).toBeNull()
  expect(screen.getByRole('alert')).toBeTruthy()
})

test.each([
  {workspace:'other'},{release:'new'},{honey_id:'other'},{rule_version:'other'},{relation:'R04'},
  {args:['256','0','257']},{member:false},{tables:['fileIn']},{blocks:1.5},
  {comparedToRelease:'false'},{recomputed:'true'},{differences:{length:0}},
])('reject altered report %# before showing comparison',async alteration=>{
  const host:ReplayHost={replay:async(_,part)=>{
    part(0)
    return {...report,...alteration} as Report
  }}
  render(<ReplayPanel binding={binding} tables={tables} host={host}/>)
  replay()
  expect(await screen.findByText('回放失败')).toBeTruthy()
  expect(screen.queryByText(pass)).toBeNull()
  expect(screen.queryByText(/复算 ·/)).toBeNull()
})

test('missing release comparison and omitted read set cannot pass verification',async()=>{
  const host:ReplayHost={replay:async(_,part)=>{part(0);return {...report,comparedToRelease:false}}}
  const view=render(<ReplayPanel binding={binding} tables={tables} host={host}/>)
  replay()
  await screen.findByText(/未比对可信发布/)
  view.rerender(<ReplayPanel binding={binding} tables={tables}
    host={{replay:async(_,part)=>{part(0);return {...report,tables:undefined}}}}/>)
  replay()
  await screen.findByText('未核对读取表')
  expect(screen.queryByText(pass)).toBeNull()
})

test('cancelled run cannot supply progress or success to a replacement run',async()=>{
  const first=deferred<Report>(), second=deferred<Report>()
  let late!:(n:number)=>void
  let firstSignal!:AbortSignal
  let runs=0
  const host:ReplayHost={replay:(_,part,signal)=>{
    if (++runs===1) {late=part;firstSignal=signal;return first.promise}
    part(0)
    return second.promise
  }}
  render(<ReplayPanel binding={binding} tables={tables} host={host}/>)
  replay()
  fireEvent.click(screen.getByText('取消'))
  expect(firstSignal.aborted).toBe(true)
  expect(screen.queryByText(/已接收/)).toBeNull()
  replay()
  await act(async()=>{late(0);late(1);first.resolve(report)})
  expect(screen.queryByText(pass)).toBeNull()
  expect(screen.getByText(/已接收 1 块/)).toBeTruthy()
  await act(async()=>second.resolve({...report,integrity:'corrupt'}))
  expect(screen.getByText('归档损坏')).toBeTruthy()
  expect(screen.queryByText(pass)).toBeNull()
})

test('a changed release interrupts the old run and revocation removes even a completed report',async()=>{
  const pending=deferred<Report>()
  const grant=new AbortController()
  let signal!:AbortSignal
  const host:ReplayHost={grant:grant.signal,replay:async(input,part,abort)=>{
    part(0)
    if(input.release==='old'){signal=abort;return pending.promise}
    return {...report,...input}
  }}
  const view=render(<ReplayPanel binding={binding} tables={tables} host={host}/>)
  replay()
  view.rerender(<ReplayPanel binding={{...binding,release:'new'}} tables={tables} host={host}/>)
  expect(signal.aborted).toBe(true)
  await act(async()=>pending.resolve(report))
  expect(screen.queryByText(pass)).toBeNull()
  replay()
  await screen.findByText(pass)
  act(()=>grant.abort())
  expect(screen.queryByText(pass)).toBeNull()
  expect(screen.queryByText(/复算 ·/)).toBeNull()
  expect(screen.queryByText('离线回放')).toBeNull()
})

test('revocation during export prevents completion even if host ignores abort',async()=>{
  const grant=new AbortController(), pending=deferred<Report>()
  let signal!:AbortSignal
  const host:ReplayHost={grant:grant.signal,export:(_,part,abort)=>{
    signal=abort
    part(0)
    return pending.promise
  }}
  render(<ReplayPanel binding={binding} tables={tables} host={host}/>)
  fireEvent.click(screen.getByText('导出蜜'))
  act(()=>grant.abort())
  expect(signal.aborted).toBe(true)
  await act(async()=>pending.resolve(report))
  expect(screen.queryByText('归档已导出')).toBeNull()
  expect(screen.queryByText(/已接收/)).toBeNull()
})
