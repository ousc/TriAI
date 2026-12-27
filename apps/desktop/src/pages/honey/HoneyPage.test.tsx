import { afterEach, expect, test, vi } from 'vitest'
import { act, cleanup, fireEvent, render, screen, within } from '@testing-library/react'
import { HoneyPage, type Explanation } from './HoneyPage'
import { SourceViewer, type Anchor, type Archive } from './SourceViewer'
import { ReplayPanel, type Report } from './ReplayPanel'
afterEach(()=>{
  cleanup()
  vi.unstubAllGlobals()
  document.documentElement.removeAttribute('data-reduce-motion')
})
const context={workspace:'w',release:'fixed'}
const anchor:Anchor={kind:'document',object:'obj',revision:'doc-1',start:'1',end:'13',location:'设计'}
const data:Explanation={...context,honey_id:'h',rule_version:'triai/1',relation:'R68',args:['1','2','3'],
  member:false,tables:['candidateAt','rejected'],scope:'快照 1',support:[{label:'记录甲'}],against:[{label:'记录乙'}],
  premises:[{rule:'审核来源',description:'原任务与候选对应'}]}

test('the locator lights once for a pinned answer and disappears on a release switch',async()=>{
  let resolve!:(answer:Explanation)=>void
  const host={explain:()=>new Promise<Explanation>(done=>{resolve=done})}
  const subject={honey_id:'h'}
  const view=render(<HoneyPage context={context} host={host} subject={subject}/>)
  const locator=()=>view.container.querySelector('.honey-locator')
  expect(locator()).toBeNull()
  await act(async()=>resolve(data))
  const first=locator()!
  expect(first.getAttribute('data-motion')).toBe('running')
  expect(first.getAttribute('aria-hidden')).toBe('true')
  fireEvent.animationEnd(first)
  view.rerender(<HoneyPage context={context} host={host} subject={subject}/>)
  expect(locator()).toBe(first)
  expect(first.getAttribute('data-motion')).toBe('static')
  const next={...context,release:'next'}
  view.rerender(<HoneyPage context={next} host={host} subject={subject}/>)
  expect(first.isConnected).toBe(false)
  expect(locator()).toBeNull()
  await act(async()=>resolve({...data,...next}))
  const second=locator()!
  expect(second.getAttribute('data-motion')).toBe('running')
  view.rerender(<HoneyPage context={context} host={host} subject={subject}/>)
  expect(second.isConnected).toBe(false)
  await act(async()=>resolve({...data,...next}))
  expect(locator()).toBeNull()
})

test('a live motion preference stops the glow without replaying it on re-enable',async()=>{
  const view=render(<HoneyPage context={context} host={{explain:async()=>data}} subject={{honey_id:'h'}}/>)
  await screen.findByText('关系不成立')
  const motion=()=>view.container.querySelector('.honey-locator')?.getAttribute('data-motion')
  expect(motion()).toBe('running')
  await act(async()=>{document.documentElement.setAttribute('data-reduce-motion','')})
  expect(motion()).toBe('static')
  await act(async()=>{document.documentElement.removeAttribute('data-reduce-motion')})
  expect(motion()).toBe('static')
})

test('system reduced motion keeps the original readable without a light animation',async()=>{
  vi.stubGlobal('matchMedia',()=>({matches:true}))
  const view=render(<SourceViewer archive={archive(new AbortController().signal)} context={context} honey_id="h" anchor={anchor}/>)
  await screen.findByText('展开上下文')
  expect(view.container.querySelector('.honey-locator')?.getAttribute('data-motion')).toBe('static')
  expect(view.container.querySelector('mark')?.textContent).toBe('蜜🙂\r\n文')
})

test('negative answer retains conflicting records and the pinned read scope',async()=>{
  const explain=vi.fn(async()=>data)
  const subject={relation:'R68',args:['1','2','3']}
  render(<HoneyPage context={context} subject={subject} host={{explain}}/>)
  expect(await screen.findByText('关系不成立')).toBeTruthy()
  expect(explain).toHaveBeenCalledWith({...context,subject,view:'summary'},expect.anything())
  expect(screen.getByText(/candidateAt、rejected/)).toBeTruthy()
  expect(screen.getByText('记录甲')).toBeTruthy()
  expect(screen.getByText('记录乙')).toBeTruthy()
  fireEvent.click(screen.getByText('审核来源'))
  expect(screen.getByText('原任务与候选对应')).toBeTruthy()
})
test('a stale response or missing object never becomes an empty explanation',async()=>{
  const {rerender}=render(<HoneyPage context={context} subject={{honey_id:'h'}} host={{explain:async()=>({...data,member:true})}}/>)
  expect(await screen.findByText('关系成立')).toBeTruthy()
  rerender(<HoneyPage context={context} subject={{honey_id:'another'}} host={{explain:async()=>data}}/>)
  expect(await screen.findByRole('alert')).toBeTruthy()
  expect(screen.queryByText('记录甲')).toBeNull()
  rerender(<HoneyPage context={context} subject={{honey_id:'bad'}} host={{explain:async()=>{throw Error()}}}/>)
  expect(await screen.findByRole('alert')).toBeTruthy()
})
function archive(grant:AbortSignal):Archive {
  return {grant,async read({contextPages}) {
    const bytes=new TextEncoder().encode(contextPages?'a蜜🙂\r\n文b':'蜜🙂\r\n文')
    return {...context,honey_id:'h',object:'obj',revision:'doc-1',size:'14',offset:contextPages?'0':'1',bytes,more:!contextPages}
  }}
}
test('local sources open only on request and discard excerpts on collapse and revocation',async()=>{
  const grant=new AbortController()
  const read=vi.fn(archive(grant.signal).read)
  const host={archive:{grant:grant.signal,read},explain:async()=>({
    ...data,support:[{label:'设计说明',anchor}],against:[{label:'回归记录'}],
  })}
  const {container}=render(<HoneyPage context={context} subject={{honey_id:'h'}} host={host}/>)
  const list=await screen.findByRole('list',{name:'支持'})
  const group=screen.getByRole('button',{name:/支持.*1/})
  expect(group.getAttribute('aria-controls')).toBe(list.id)
  expect(within(list).getByText('设计说明')).toBeTruthy()
  expect(screen.getByRole('list',{name:'反证'}).textContent).toContain('回归记录')
  expect(container.querySelector('a,iframe,img')).toBeNull()
  const open=within(list).getByRole('button',{name:'查看原文'})
  fireEvent.mouseOver(open)
  open.focus()
  expect(read).not.toHaveBeenCalled()
  fireEvent.click(open)
  const excerpt=await screen.findByRole('region',{name:'文档原文 · 设计'})
  expect(read).toHaveBeenCalledWith({...context,honey_id:'h',anchor,contextPages:0},expect.anything())
  expect(excerpt.querySelector('mark')?.textContent).toBe('蜜🙂\r\n文')
  fireEvent.click(group)
  expect(excerpt.isConnected).toBe(false)
  expect(read.mock.calls[0][1].aborted).toBe(true)
  expect(group.getAttribute('aria-expanded')).toBe('false')
  fireEvent.click(group)
  expect(read).toHaveBeenCalledTimes(1)
  fireEvent.click(within(list).getByRole('button',{name:'查看原文'}))
  await screen.findByRole('region',{name:'文档原文 · 设计'})
  act(()=>grant.abort())
  expect(container.querySelector('pre')).toBeNull()
  expect(screen.queryByRole('button',{name:'查看原文'})).toBeNull()
  expect(within(list).getByText('设计说明')).toBeTruthy()
})
test('source pagination retains UTF-8 byte offsets and strips all text upon revocation',async()=>{
  const grant=new AbortController()
  const {container}=render(<SourceViewer archive={archive(grant.signal)} context={context} honey_id="h" anchor={anchor}/>)
  const expand=await screen.findByText('展开上下文')
  expect(container.querySelector('.honey-locator')?.getAttribute('data-motion')).toBe('running')
  fireEvent.click(expand)
  await screen.findByText(/字节/)
  expect(container.querySelector('.honey-locator')?.getAttribute('data-motion')).toBe('static')
  expect(container.querySelector('mark')?.textContent).toBe('蜜🙂\r\n文')
  expect(container.querySelector('pre')?.textContent).toBe('a蜜🙂\r\n文b')
  act(()=>grant.abort())
  expect(container.querySelector('.honey-locator')).toBeNull()
  expect(screen.getByRole('alert').textContent).toContain('原文授权已撤销')
  expect(container.textContent).not.toContain('蜜')
})
test.each(['2','15'])('invalid UTF-8 or bounds fail closed for end %s',async end=>{
  render(<SourceViewer archive={archive(new AbortController().signal)} context={context} honey_id="h" anchor={{...anchor,end}}/>)
  expect((await screen.findByRole('alert')).textContent).toContain('无法读取归档片段')
  expect(document.querySelector('mark')).toBeNull()
  expect(document.querySelector('.honey-locator')).toBeNull()
})
const report:Report={...data,blocks:2,integrity:'complete',recomputed:false,differences:[],comparedToRelease:true}
test.each([
  [report,[0,1],'复算与发布一致'],
  [report,[0],'归档缺块或乱序'],
  [report,[1,0],'归档缺块或乱序'],
  [{...report,integrity:'corrupt'},[0,1],'归档损坏'],
  [{...report,differences:['来源缺行']},[0,1],'与原记录不符'],
  [{...report,recomputed:true},[0,1],'复算不符'],
] as const)('replay checks integrity and result %#',async(result,parts,message)=>{
  render(<ReplayPanel binding={data} tables={data.tables} host={{replay:async(_,part)=>{
    parts.forEach(part);return result
  }}}/>)
  fireEvent.click(screen.getByText('离线回放'))
  expect(await screen.findByText(message)).toBeTruthy()
})
test('cancellation discards late success',async()=>{
  let resolve!:(value:Report)=>void
  render(<ReplayPanel binding={data} tables={[]} host={{export:async(_,part)=>{
    part(0);part(1);return new Promise<Report>(done=>{resolve=done})
  }}}/>)
  fireEvent.click(screen.getByText('导出蜜'))
  fireEvent.click(screen.getByText('取消'))
  await act(async()=>resolve(report))
  expect(screen.getByText('已取消')).toBeTruthy()
  expect(screen.queryByText('归档已导出')).toBeNull()
})
