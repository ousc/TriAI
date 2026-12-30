import { selectChoice } from '@/components/ui/selectChoice'
import { act, cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react'
import { afterEach, expect, test, vi } from 'vitest'
import { App } from '../../App'
import { ServiceError, type Release } from '../../api/contracts'
import { navigate, pages, parseRoute, type Route } from '../../navigation/routes'
import { sampleHost } from '../overview/sampleHost'
import type { SearchHost, SearchResult } from '../search/SearchPage'

afterEach(()=>{cleanup();history.replaceState(null,'','/')})
// The shared release gate applies to all pages. Empty and partial states
// are projection-specific; a missing object is not a negative answer.
const matrix = {
  overview:['首版未发布','语言覆盖不足'],
  repositories:['无仓库','挂载目标不可用'],
  knowledge:['无声明','符号覆盖未知'],
  search:['无命中','索引缺失'],
  calls:['无调用','事件链未覆盖'],
  impact:['无受影响项','迁移未决'],
  compare:['无差异','单侧缺失'],
  honey:['未指定关系','归档损坏'],
  review:['无审核组','完整性证书缺失'],
  integrations:['未安装','尚未握手'],
  tasks:['无任务','部分失败'],
  pulls:['无提交请求','权限不足'],
  settings:['无保存偏好','能力受限'],
} satisfies Record<keyof typeof pages,[string,string]>
const context={workspace:'fixture',release:'38ac91f'}
const resolve=async (pinned?:Release)=>pinned??context
function defer<T>() {
  let done!:(value:T)=>void
  return {promise:new Promise<T>(resolve=>{done=resolve}),finish:(value:T)=>done(value)}
}
test.each(Object.keys(matrix) as Route['page'][])('%s keeps the release gate on loading, disconnect, busy, expiry and retry',async page=>{
  navigate({page,context})
  const ready=defer<Release>()
  const open=vi.fn(async (_pinned?:Release,_signal?:AbortSignal)=>ready.promise)
    .mockRejectedValueOnce(new ServiceError('UNAVAILABLE'))
    .mockRejectedValueOnce(new ServiceError('BUSY'))
    .mockRejectedValueOnce(new ServiceError('NO_RELEASE'))
  const view=vi.fn(()=> <div>授权后才可见</div>)
  render(<App resolve={open} renderPage={view}/>)
  for (let i=0;i<3;i++) {
    expect(await screen.findByRole('alert')).toBeTruthy()
    expect(view).not.toHaveBeenCalled()
    fireEvent.click(screen.getByText('重试'))
  }
  expect(screen.getByText(/正在核对工作区/)).toBeTruthy()
  await act(async()=>ready.finish(context))
  expect(screen.getByText('授权后才可见')).toBeTruthy()
  expect(open.mock.calls.map(([pinned])=>pinned)).toEqual(Array(4).fill(context))
  expect(view).toHaveBeenCalledWith(expect.objectContaining({page,context}))
})
test.each(Object.keys(matrix) as Route['page'][])('%s denies access without offering a retry',async page=>{
  navigate({page,context})
  const view=vi.fn(()=> <div>授权后才可见</div>)
  render(<App resolve={async()=>{throw new ServiceError('FORBIDDEN')}} renderPage={view}/>)
  expect(await screen.findByRole('alert')).toBeTruthy()
  expect(view).not.toHaveBeenCalled()
  expect(screen.queryByRole('button',{name:'重试'})).toBeNull()
})

function hit(scope:Release,label:string):SearchResult {
  return {...scope,items:[{...scope,entity:'1',fragment:'2',origin:'code',repository:'repo',label,
    excerpt:'fn '+label,reason:'名称',score:1,channel:'exact'}],
    next_cursor:null,coverage:'partial',channels:{text:null,vector:null}}
}
function withSearch(workspace:string,search:SearchHost['search']) {
  return {...sampleHost(),workspace,history:undefined,
    search:{repositories:['repo'],search,locate:vi.fn()}}
}
test('changing workspace drops delayed search, then another grant removes already displayed archive bytes',async()=>{
  const pending=defer<SearchResult>()
  const old=withSearch('fixture',vi.fn(()=>pending.promise))
  const nextContext={workspace:'second',release:context.release}
  const next=withSearch('second',async scope=>hit(scope,'new-result'))
  navigate({page:'search',context})
  const view=render(<App resolve={resolve} workspaceHost={old}/>)
  fireEvent.change(await screen.findByLabelText('检索内容'),{target:{value:'sensitive'}})
  await waitFor(()=>expect(old.search.search).toHaveBeenCalledOnce())
  act(()=>navigate({page:'search',context:nextContext}))
  view.rerender(<App resolve={resolve} workspaceHost={next}/>)
  const input=await screen.findByLabelText('检索内容') as HTMLInputElement
  expect(input.value).toBe('')
  fireEvent.change(input,{target:{value:'new'}})
  await screen.findByText('new-result')
  await act(async()=>pending.finish(hit(context,'stale-result')))
  expect(view.container.textContent).not.toContain('stale-result')
  expect(screen.getByText('new-result')).toBeTruthy()

  act(()=>navigate({page:'honey',context,selection:'1000'}))
  view.rerender(<App resolve={resolve} workspaceHost={old}/>)
  fireEvent.click((await screen.findAllByText('查看原文'))[0])
  await screen.findByText(/字节/)
  expect(view.container.textContent).toContain('fn publish')
  act(()=>navigate({page:'search',context:nextContext}))
  view.rerender(<App resolve={resolve} workspaceHost={next}/>)
  await screen.findByLabelText('检索内容')
  expect(view.container.textContent).not.toContain('fn publish')
})

test('revoked archive requests cannot restore bytes after workspace reauthorization',async()=>{
  const original=sampleHost()
  const archive=original.honey!.archive!
  const pending=defer<Awaited<ReturnType<typeof archive.read>>>()
  const read=vi.fn((..._args:Parameters<typeof archive.read>)=>pending.promise)
  const first={...original,honey:{...original.honey!,archive:{...archive,read}}}
  navigate({page:'honey',context,selection:'1000'})
  const view=render(<App resolve={resolve} workspaceHost={first}/>)
  fireEvent.click((await screen.findAllByText('查看原文'))[0])
  await waitFor(()=>expect(read).toHaveBeenCalledOnce())
  const [request,signal]=read.mock.calls[0]
  const result=await archive.read(request,signal)
  await act(async()=>original.settings!.revoke!({...context,generation:'1'},new AbortController().signal))
  expect(signal.aborted).toBe(true)
  expect(screen.getByRole('alert').textContent).toContain('撤销')
  view.rerender(<App resolve={resolve} workspaceHost={{...sampleHost(),generation:'2'}}/>)
  await screen.findAllByText('查看原文')
  await act(async()=>pending.finish(result))
  expect(view.container.textContent).not.toContain('fn publish')
})

test('disconnected query retains pinned filters, distinguishes errors and empty result, and never repins on cancellation',async()=>{
  const query=vi.fn<SearchHost['search']>()
    .mockRejectedValueOnce(new ServiceError('NO_RELEASE'))
    .mockRejectedValueOnce(new ServiceError('BAD_QUERY'))
    .mockRejectedValueOnce(new ServiceError('UNAVAILABLE'))
    .mockResolvedValueOnce({...hit(context,'unused'),items:[],coverage:'complete'})
    .mockRejectedValueOnce(new ServiceError('CANCELLED'))
  const host=withSearch('fixture',query)
  navigate({page:'search',context})
  const open=vi.fn(resolve)
  render(<App resolve={open} workspaceHost={host}/>)
  selectChoice(await screen.findByLabelText('仓库'),'repo')
  selectChoice(screen.getByLabelText('来源'),'document')
  fireEvent.change(screen.getByLabelText('检索内容'),{target:{value:'doc'}})
  for (const message of ['指定发布不可用','检索条件无效','无法读取检索结果']) {
    expect((await screen.findByRole('alert')).textContent).toContain(message)
    fireEvent.click(screen.getByText('重新搜索'))
  }
  await screen.findByText(/无匹配结果/)
  expect(screen.queryByRole('alert')).toBeNull()
  fireEvent.change(screen.getByLabelText('检索内容'),{target:{value:'doc2'}})
  await screen.findByText('已取消检索')
  expect(query).toHaveBeenCalledTimes(5)
  for (const [request] of query.mock.calls) {
    expect(request).toMatchObject({...context,repository:'repo',origin:'document'})
    expect(request.cursor).toBeUndefined()
  }
  expect(open).toHaveBeenCalledOnce()
  expect(parseRoute(location.hash)?.context).toEqual(context)
})
