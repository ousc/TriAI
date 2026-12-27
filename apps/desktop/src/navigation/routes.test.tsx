import { act, cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react'
import { afterEach, expect, test, vi } from 'vitest'
import { App } from '../App'
import { navigate, pages, parseRoute, routeHref, type Context, type Route } from './routes'

afterEach(() => { cleanup(); history.replaceState(null, '', '/') })
const a = {workspace:'工作区 α & #1', release:'18446744073709551618222'}
const b = {workspace:'工作区 β', release:'1802'}
const first = {page:'calls', context:a, selection:'id+1'} as const
const second = {page:'honey', context:b, selection:'id+2'} as const
const renderPage = (route: Route) => <output>{route.context?.workspace}:{route.context?.release}:{route.selection}</output>

test('all page names roundtrip; extra service fields cannot enter links', () => {
  expect(Object.keys(pages)).toHaveLength(12)
  for (const page of Object.keys(pages) as Route['page'][]) {
    const route = {...first,page,context:{...a, token:'SECRET'}, source:'PRIVATE'}
    expect(routeHref(route)).not.toMatch(/SECRET|PRIVATE/)
    expect(parseRoute(routeHref(route))).toEqual({...first,page})
  }
})

test.each(['#/missing', '#/constructor', '#/calls?workspace=a', '#/calls?selection=x',
  '#/honey?workspace=a&release=1&release=2', '#/calls?workspace=a&release=%ZZ',
  '#/calls?workspace=a&release=x&token=t', '#/calls?workspace=&release=x'])('rejects %s before service access', hash => {
  history.replaceState(null, '', hash)
  const resolve = vi.fn()
  render(<App resolve={resolve} />)
  expect(screen.getByRole('alert').textContent).toContain('链接无效')
  expect(resolve).not.toHaveBeenCalled()
})

test('back, forward and remount restore the exact workspace, release and selection', async () => {
  navigate(first)
  const props = { resolve: async (ctx?: Context) => ctx!, renderPage }
  const mounted = render(<App {...props} />)
  const read = (ctx: Context, selection: string) => screen.findByText(ctx.workspace + ':' + ctx.release + ':' + selection)
  await read(a, first.selection)
  act(() => navigate(second))
  await read(b, second.selection)
  fireEvent.click(screen.getByLabelText('后退'))
  await read(a, first.selection)
  fireEvent.click(screen.getByLabelText('前进'))
  await read(b, second.selection)
  mounted.unmount()
  render(<App {...props} />)
  await read(b, second.selection)
})

test('obsolete reads abort and a mismatched context never replaces a missing version', async () => {
  navigate(first)
  const resolve = vi.fn(async (ctx?: Context, _signal?: AbortSignal) => ctx === undefined ? b : a)
  render(<App resolve={resolve} renderPage={renderPage} />)
  await screen.findByRole('status')
  act(() => navigate(second))
  expect(resolve.mock.calls[0][1]?.aborted).toBe(true)
  await waitFor(() => expect(screen.getByRole('alert').textContent).toContain('不匹配'))
  expect(screen.queryByText(/工作区 α/)).toBeNull()
  expect(resolve.mock.calls.map(call=>call[0])).toEqual([a,b])
})

test('disconnected desktop never displays fixture content', () => {
  render(<App />)
  expect(screen.getByRole('alert').textContent).toContain('服务不可用')
  expect(screen.queryByText('messenger')).toBeNull()
})

test('service adapter pins the first context and never retries a lost version as Head', async () => {
  const { createService } = await import('../api/contracts')
  const calls: unknown[] = []
  const service = createService({protocol: 1, async send({id, args}) {
    calls.push(args)
    if (calls.length > 1) return {id,error:'NO_RELEASE'}
    return {id,result:{...a, rule_version:'triai/1', targets:[], snapshots:[], changes:[]}}
  }})
  render(<App service={service} renderPage={renderPage} />)
  expect((await screen.findByRole('alert')).textContent).toContain('指定发布不可用')
  expect(parseRoute(location.hash)?.context).toEqual(a)
  fireEvent.click(screen.getByText('重试'))
  await screen.findByRole('alert')
  expect(calls).toEqual([{},a,a])
})

test('revoking the host grant immediately hides sensitive content across history navigation',async()=>{
  const {sampleHost} = await import('../pages/overview/sampleHost')
  const controller = new AbortController()
  const host = {...sampleHost(),grant:controller.signal}
  const context = {workspace:'fixture',release:'38ac91f'}
  navigate({page:'overview',context})
  render(<App workspaceHost={host} resolve={async()=>context}/>)
  await screen.findByText('当前可查发布')
  act(()=>controller.abort())
  expect(screen.queryByText('当前可查发布')).toBeNull()
  act(()=>navigate({page:'repositories',context}))
  expect(screen.getByRole('alert').textContent).toContain('授权已撤销')
  expect(screen.queryByText('添加仓库')).toBeNull()
})
