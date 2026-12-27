import { act, cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react'
import { afterEach, expect, test, vi } from 'vitest'
import { App } from '../../App'
import { ServiceError } from '../../api/contracts'
import { navigate, parseRoute } from '../../navigation/routes'
import { sampleHost } from '../overview/sampleHost'
import type { HistoryHost } from './ReleasePicker'

afterEach(() => {cleanup();history.replaceState(null,'','/')})

test('head notification preserves the pinned reader; explicit switch discards selection and retires the old cursor', async () => {
  const host = sampleHost()
  const old = {workspace:'fixture',release:'old'}
  const next = {...old,release:'new'}
  let notify!: (value:string) => void
  const read = vi.fn<HistoryHost['history']>().mockImplementation(async ({workspace,cursor}) => ({
    workspace,releases:['new','old'],next_cursor:cursor ? null : 'old-page',
    details:new Map(['new','old'].map(id => [id,{commit:id,profile:'release',dependencies:['bus']}]))
  }))
  host.history = {history:read,subscribe(_workspace,callback) { notify = callback; return () => {} }}
  navigate({page:'tasks',context:old,selection:'task1'})
  const resolve = vi.fn(async (context?:typeof old) => {
    if (context?.release === 'new') throw new ServiceError('NO_RELEASE')
    return old
  })
  render(<App workspaceHost={host} resolve={resolve} renderPage={route => <p>阅读 {route.context.release}</p>}/>)
  await screen.findByText('阅读 old')
  await waitFor(() => expect(notify).toBeTypeOf("function"))
  act(() => notify('new'))
  expect(parseRoute(location.hash)?.selection).toBe('task1')
  expect(resolve).toHaveBeenCalledTimes(1)
  fireEvent.click(screen.getByText('发布历史 · old'))
  const current=await screen.findByRole('button',{name:'当前发布 old'})
  expect(current.textContent).toBe('当前')
  expect(current.closest('li')?.getAttribute('aria-current')).toBe('true')
  fireEvent.click(await screen.findByRole('button',{name:'加载更多发布'}))
  await waitFor(() => expect(read.mock.calls[1]?.[0]).toEqual({workspace:'fixture',cursor:'old-page'}))
  fireEvent.click(screen.getByText('切换至新发布'))
  expect((await screen.findByRole('alert')).textContent).toContain('指定发布不可用')
  expect(parseRoute(location.hash)).toEqual({page:'tasks',context:next})
  expect(resolve.mock.calls.map(call=>call[0])).toEqual([old,next])
  await waitFor(() => expect(read.mock.calls.at(-1)?.[0]).toEqual({workspace:'fixture'}))
})

test('expired history restarts at the beginning, then denial clears release labels and stops watching',async()=>{
  const context={workspace:'fixture',release:'old'}
  const stop=vi.fn()
  const read=vi.fn<HistoryHost['history']>()
  const list={workspace:'fixture',releases:['private'],next_cursor:'opaque',
    details:new Map([['private',{commit:'secret',profile:'release',dependencies:[]}]])}
  read.mockResolvedValueOnce(list).mockRejectedValueOnce(new ServiceError('BAD_CURSOR'))
    .mockResolvedValueOnce(list).mockRejectedValueOnce(new ServiceError('FORBIDDEN'))
  const host={...sampleHost(),history:{history:read,subscribe:()=>stop}}
  navigate({page:'tasks',context})
  render(<App workspaceHost={host} resolve={async()=>context} renderPage={()=>null}/>)
  fireEvent.click(await screen.findByText('发布历史 · old'))
  await screen.findByText('配置 release · 无依赖')
  fireEvent.click(await screen.findByRole('button',{name:'加载更多发布'}))
  fireEvent.click(await screen.findByText('重新读取第一页'))
  fireEvent.click(await screen.findByRole('button',{name:'加载更多发布'}))
  await screen.findByText('当前授权无法访问此内容。')
  expect(screen.queryByText('secret')).toBeNull()
  expect(screen.queryByText('重试')).toBeNull()
  expect(read.mock.calls.map(([args])=>args.cursor)).toEqual([undefined,'opaque',undefined,'opaque'])
  expect(stop).toHaveBeenCalledOnce()
})
