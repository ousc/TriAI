import { selectChoice } from '@/components/ui/selectChoice'
import { afterEach, beforeEach, expect, test, vi } from 'vitest'
import { act, cleanup, fireEvent, render, screen } from '@testing-library/react'
import { ServiceError } from '../../api/contracts'
import { parseRoute } from '../../navigation/routes'
import { SearchPage, type SearchHit, type SearchHost, type SearchResult } from './SearchPage'
import { sampleSearchHost } from './sampleSearchHost'

beforeEach(()=>{ vi.useFakeTimers() })
afterEach(()=>{ cleanup(); vi.useRealTimers(); history.replaceState(null,'','/') })
const context = {workspace:'w',release:'r'}
const exact = (label:string):SearchHit => ({
  ...context,repository:'core',origin:'code',entity:'999999999999999999999',fragment:label,
  label,excerpt:'fn '+label,reason:'符号名匹配',channel:'exact',score:1,
})
const descriptor = {...context,tokenizer:'tok1',chunker:'chunk1',generation:'g1'}
const vector = {...descriptor,generation:'g2',model:'model2',dimensions:128,distance:'cosine'}
function page(items:SearchHit[],next_cursor:string|null=null):SearchResult {
  return {...context,items,next_cursor,channels:{text:descriptor,vector},coverage:'complete'}
}
function mount(search:SearchHost['search']) {
  const host = {search:vi.fn(search),repositories:['core','bus'],locate:vi.fn()}
  render(<SearchPage context={context} host={host}/>)
  return host
}
function change(name:string,value:string) {
  const control=screen.getByLabelText(name)
  if(control.getAttribute('role')==='combobox') selectChoice(control,value)
  else fireEvent.change(control,{target:{value}})
}
async function tick() {
  await act(async()=>{ await vi.advanceTimersByTimeAsync(160) })
}
function delayed() {
  let resolve!:(value:SearchResult)=>void
  const promise = new Promise<SearchResult>(done=>{resolve=done})
  return {promise,resolve}
}

test('slow earlier request and explicit cancellation cannot publish late hits',async()=>{
  const old = delayed()
  const last = delayed()
  const host = mount(async req=>req.text==='a'?old.promise:req.text==='abc'?last.promise:page([exact('new')]))
  change('检索内容','a')
  await tick()
  change('检索内容','ab')
  expect(host.search.mock.calls[0][1].aborted).toBe(true)
  await tick()
  await act(async()=>old.resolve(page([exact('stale')])))
  expect(screen.getByText('new')).toBeTruthy()
  expect(screen.queryByText('stale')).toBeNull()
  change('检索内容','abc')
  await tick()
  fireEvent.click(screen.getByText('取消'))
  expect(host.search.mock.calls[2][1].aborted).toBe(true)
  await act(async()=>last.resolve(page([exact('late')])))
  expect(screen.queryByText('late')).toBeNull()
  expect(screen.getByText('已取消检索')).toBeTruthy()
})

test('source, repository and release bind the cursor; duplicates collapse by fragment, not label',async()=>{
  const doc:SearchHit = {...exact('event'),origin:'document',fragment:'f1'}
  const log:SearchHit = {...exact('event'),origin:'runtime',fragment:'f2'}
  const host = mount(async req=>req.origin ? page([]) : req.cursor ?
    page([exact('event'),doc,log],'more') : page([exact('event')],'next'))
  change('检索内容','event')
  change('仓库','core')
  await tick()
  fireEvent.click(screen.getByText('加载更多'))
  await tick()
  expect(host.search.mock.calls[1][0]).toMatchObject({...context,cursor:'next',repository:'core'})
  expect(screen.getAllByText('event')).toHaveLength(3)
  expect(screen.getAllByRole('heading')).toHaveLength(3)
  fireEvent.click(screen.getAllByText('定位片段')[1])
  expect(host.locate).toHaveBeenCalledWith({...context,repository:'core',origin:'document',
    entity:doc.entity,fragment:'f1'})
  change('来源','document')
  expect(screen.queryByText('加载更多')).toBeNull()
  await tick()
  expect(host.search.mock.calls[2][0]).toMatchObject({origin:'document',repository:'core'})
  expect(host.search.mock.calls[2][0].cursor).toBeUndefined()
  expect(screen.getByText('无匹配结果').getAttribute('role')).toBe('status')
  fireEvent.click(screen.getByText('清除筛选'))
  await tick()
  expect(host.search.mock.calls[3][0].repository).toBeUndefined()
  expect(host.search.mock.calls[3][0].origin).toBeUndefined()
  expect(screen.getByText('event')).toBeTruthy()
})

test('unready hybrid falls back to pinned exact; retry restores descriptors but excludes stale hits',async()=>{
  let ready = false
  const host = mount(async req=>{
    if (req.mode==='exact') return page([exact('fallback')])
    if (!ready) throw new ServiceError('INDEX_NOT_READY')
    return page([
      {...exact('previous'),release:'old'},
      {...exact('reindexed'),channel:'vector',generation:'g1'},
      {...exact('semantic'),channel:'vector',generation:'g2',reason:'相似片段',score:0.999},
      {...exact('other'),repository:'unknown'},
    ])
  })
  change('检索内容','event')
  await tick()
  expect(host.search.mock.calls.map(([r])=>r.mode)).toEqual(['hybrid','exact'])
  expect(screen.getByText('精确 · 可用')).toBeTruthy()
  expect(screen.getByText('语义 · 未就绪')).toBeTruthy()
  fireEvent.click(screen.getByText('定位片段'))
  expect(host.locate).toHaveBeenCalledOnce()
  ready = true
  fireEvent.click(screen.getByText('重试索引'))
  await tick()
  expect(host.search.mock.calls[2][0].mode).toBe('hybrid')
  expect(screen.getByText('语义 · g2')).toBeTruthy()
  expect(screen.getByText('已排除不匹配项')).toBeTruthy()
  expect(screen.getByText(/语义 · 相似片段/)).toBeTruthy()
  expect(screen.queryByText(/已验证|previous|reindexed|other|fallback/)).toBeNull()
})

test('a stale vector descriptor preserves text; a changed index rejects continuation',async()=>{
  mount(async req=>req.cursor ? page([exact('mixed')]) : {
    ...page([{...exact('ok'),channel:'text',generation:'g1'},
      {...exact('expired'),channel:'vector',generation:'g2'}],'next'),
    channels:{text:descriptor,vector:{...vector,release:'old'}},
  })
  change('检索内容','ok')
  await tick()
  expect(screen.getByText('词法 · g1')).toBeTruthy()
  expect(screen.getByText('语义 · 未就绪')).toBeTruthy()
  expect(screen.queryByText('expired')).toBeNull()
  fireEvent.click(screen.getByText('加载更多'))
  await tick()
  expect(screen.getByRole('alert').textContent).toContain('不一致')
  expect(screen.queryByText('mixed')).toBeNull()
  expect(screen.getByText('ok')).toBeTruthy()
})

test('demo document opens the matching version and declaration without leaking the search text',async()=>{
  const scope = {workspace:'fixture',release:'38ac91f'}
  render(<SearchPage context={scope} host={sampleSearchHost()}/>)
  change('检索内容','dispatch(data);')
  change('来源','document')
  await tick()
  fireEvent.click(screen.getByText('定位片段'))
  expect(parseRoute(location.hash)).toEqual({page:'knowledge',context:scope,selection:JSON.stringify(['1','260'])})
})

test('runtime selection opens the precise archived event without requiring a second reader',async()=>{
  render(<SearchPage context={{workspace:'fixture',release:'38ac91f'}} host={sampleSearchHost()}/>)
  change('检索内容','开始发布')
  change('来源','runtime')
  await tick()
  fireEvent.click(screen.getByText('定位片段'))
  expect(screen.getByRole('region',{name:'开始发布 · 38ac91f'}).textContent).toContain('src/channel.rs:42')
  fireEvent.click(screen.getByRole('button',{name:'收起片段'}))
  expect(screen.queryByRole('button',{name:'收起片段'})).toBeNull()
})

test.each(['unknown','partial'] as const)('empty %s page does not imply no matches', async coverage=>{
  mount(async()=>({...page([]),coverage}))
  change('检索内容','symbol')
  await tick()
  expect(screen.getByText(coverage==='unknown'?/覆盖范围未知/:/部分覆盖/)).toBeTruthy()
  expect(screen.queryByText('无匹配结果')).toBeNull()
})

test('timeout retries the pinned request, then revocation stops retries',async()=>{
  let attempts=0
  const host=mount(async()=>{throw new ServiceError(++attempts===1?'TIMEOUT':'FORBIDDEN')})
  change('检索内容','symbol')
  await tick()
  expect(screen.getByRole('alert').textContent).toContain('超时')
  expect(screen.queryByText('无匹配结果')).toBeNull()
  fireEvent.click(screen.getByText('重新搜索'))
  await tick()
  expect(host.search.mock.calls).toHaveLength(2)
  expect(host.search.mock.calls[1][0]).toEqual(host.search.mock.calls[0][0])
  expect(screen.getByRole('alert').textContent).toContain('无权查看结果')
  expect(screen.queryByText('重新搜索')).toBeNull()
})
