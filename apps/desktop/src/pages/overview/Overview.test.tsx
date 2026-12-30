import { afterEach, expect, test, vi } from 'vitest'
import { cleanup, fireEvent, render, screen } from '@testing-library/react'
import { App, DesktopApp } from '../../App'
import type { NativeBridge } from '../../api/native'
import { ServiceError } from '../../api/contracts'
import { createFixture } from '../../api/fixture'
import { navigate, parseRoute } from '../../navigation/routes'
import { Overview, type Summary } from './Overview'
import { sampleHost } from './sampleHost'

afterEach(() => { cleanup(); vi.unstubAllGlobals(); history.replaceState(null,'','/') })
const context = {workspace:'w',release:'stable'}
const summary: Summary = {
  ...context, pending:null, target:null, mounts:[
    {slot:'root',repository:'core',commit:'a123',languages:[{name:'仓颉',coverage:'partial'}]},
    {slot:'shared',repository:'core',commit:'b345',languages:[]},
  ],
}

test('no release allows the first repository; an expired deep link cannot enter bootstrap mode', async () => {
  const host = sampleHost()
  const service = createFixture({error:'NO_RELEASE'})
  const mounted = render(<App workspaceHost={host} service={service}/>)
  const add = await screen.findByRole('button',{name:'添加仓库'})
  expect(add.querySelector('svg')).toBeTruthy()
  expect(screen.getByRole('img',{name:/三位宁芙/})).toBeTruthy()
  expect(screen.getByRole('heading',{name:'尚未发布首个版本'})).toBeTruthy()
  expect(screen.queryByText(/添加仓库后/)).toBeNull()
  fireEvent.click(add)
  expect(await screen.findByRole('heading',{name:'messenger'})).toBeTruthy()
  mounted.unmount()
  navigate({page:'overview',context:{workspace:'fixture',release:'retired'}})
  render(<App workspaceHost={host} service={service}/>)
  expect((await screen.findByRole('alert')).textContent).toContain('指定发布不可用')
  expect(screen.queryByRole('button',{name:'添加仓库'})).toBeNull()
})

test('native overview switches from a first-release check to a compact illustration without adding permissions', async () => {
  const bridge: NativeBridge = {
    protocol:1, workspace:'w', generation:'g',
    cancel:async()=>{}, subscribe:()=>()=>{},
    send:async({id})=>({id,error:'NO_RELEASE'}),
  }
  vi.stubGlobal('triAI',bridge)
  const mounted = render(<DesktopApp/>)
  const check = await screen.findByRole('button',{name:'检查首个发布'})
  expect(screen.queryByRole('button',{name:'添加仓库'})).toBeNull()
  expect(screen.getByRole('img',{name:/三位宁芙/})).toBeTruthy()
  fireEvent.click(screen.getByRole('button',{name:'暂停品牌动画'}))
  expect(screen.getByRole('button',{name:'播放品牌动画'})).toBeTruthy()
  bridge.send=async({id})=>({id,result:{...context,targets:[],snapshots:[],changes:[],rule_version:'triai/1'}})
  fireEvent.click(check)
  await screen.findByText('当前版本可查')
  fireEvent.click(screen.getByRole('button',{name:'当前版本'}))
  expect(screen.getByText('当前可查发布 · stable')).toBeTruthy()
  expect(screen.getByRole('button',{name:'配置 MCP'})).toBeTruthy()
  expect(mounted.container.querySelector('.tri-scene-welcome')).toBeNull()
  expect(screen.getByRole('button',{name:'搜索代码'})).toBeTruthy()
})

test.each(['building','failed'] as const)('separates %s target and stable release', async status => {
  const read = vi.fn(async () => ({...summary,target:{id:'job9',status}}))
  render(<Overview context={context} read={read}/>)
  const release=await screen.findByText('stable')
  expect(release.closest('h2')?.querySelector('.tri-scene-honey')).toBeTruthy()
  expect(screen.queryByRole('img',{name:/三位宁芙/})).toBeNull()
  expect(screen.getByText(/job9/).textContent).toBe(status === 'failed' ? '目标 job9 · 更新失败' : '目标 job9 · 构建中')
  fireEvent.click(screen.getByText('查看任务'))
  expect(parseRoute(location.hash)).toEqual({page:'tasks',context,selection:'job9'})
})

test('unknown coverage is distinct from partial coverage and selection is an opaque id', async () => {
  render(<Overview context={context} read={async () => summary}/>)
  await screen.findByText('仓颉 · 部分')
  expect(screen.getByText('未知')).toBeTruthy()
  expect(screen.getByText('待审核 · 未知')).toBeTruthy()
  fireEvent.click(screen.getByLabelText('定位仓库 shared'))
  expect(parseRoute(location.hash)).toEqual({page:'repositories',context,selection:'core'})
  fireEvent.click(screen.getByText(/待审核/))
  expect(parseRoute(location.hash)).toEqual({page:'review',context})
})

test('empty is different from access denial or wrong scope', async () => {
  const host = sampleHost()
  const denied = render(<App workspaceHost={host} resolve={async () => {throw new ServiceError('FORBIDDEN')}}/>)
  await screen.findByRole('alert')
  expect(screen.queryByText('尚未发布首个版本')).toBeNull()
  denied.unmount()
  render(<Overview context={context} read={async () => ({...summary,release:'old'})}/>)
  await screen.findByRole('alert')
  expect(screen.queryByText('a123')).toBeNull()
})

test('disconnected launch honors the saved motion preference before retry',async()=>{
  const key='triai.reading.1'
  const previous=localStorage.getItem(key)
  try {
    localStorage.setItem(key,JSON.stringify({reduceMotion:true}))
    const view=render(<DesktopApp/>)
    const retry=await screen.findByRole('button',{name:'重试'})
    expect(view.container.querySelector('.delphi')).toBeTruthy()
    expect(document.documentElement.hasAttribute('data-reduce-motion')).toBe(true)
    fireEvent.click(retry)
    await screen.findByRole('button',{name:'重试'})
    expect(screen.queryByRole('button',{name:/品牌动画/})).toBeNull()
  } finally {
    if(previous===null)localStorage.removeItem(key)
    else localStorage.setItem(key,previous)
  }
})
