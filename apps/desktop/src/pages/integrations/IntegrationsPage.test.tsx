import { afterEach, expect, test, vi } from 'vitest'
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react'
import { ClientTemplates, IntegrationsPage, type IntegrationHost } from './IntegrationsPage'
import codexRaw from '../../../../../integrations/clients/codex.toml?raw'
import claudeRaw from '../../../../../integrations/clients/claude-code.json?raw'
const codex=codexRaw.replace('__TRIAI_EXE__','triai'),claude=claudeRaw.replace('__TRIAI_EXE__','triai')

afterEach(cleanup)
const context={workspace:'w',release:'r'}
test('failed client checks can retry without exposing service diagnostics',async()=>{
  const access={configured:true,connection:'connected',handshake:true,source:true,skill:'workspace'} as const
  const read=vi.fn(async()=>({...context,clients:{codex:access,claude:access}}))
    .mockRejectedValueOnce(new Error('private-host-diagnostic'))
  const {container}=render(<IntegrationsPage context={context} host={{read,copy:async()=>{}}}/>)
  expect((await screen.findByRole('alert')).textContent).toBe('连接检查失败')
  expect(container.textContent).not.toContain('private-host-diagnostic')
  fireEvent.click(screen.getByRole('button',{name:'重试'}))
  await screen.findByText('已配置 · 在线')
  expect(screen.getByText('原文已授权')).toBeTruthy()
  expect(screen.getByRole('button',{name:'刷新连接'})).toBeTruthy()
  expect(read).toHaveBeenCalledTimes(2)
})

test('the clipboard only receives the selected client template regardless of private service fields',async()=>{
  const access={configured:true,connection:'connected',handshake:false,source:false,skill:'user',secret:'untrusted-private'} as const
  const copy=vi.fn(async()=>{})
  const host:IntegrationHost={copy,read:async()=>({...context,clients:{
    codex:access,claude:{...access,handshake:true,connection:'disconnected'},
  }})}
  const {container}=render(<IntegrationsPage context={context} host={host}/>)
  await screen.findByText(/连接未确认/)
  for (const [client,config,status] of [
    ['Codex',codex,'连接未确认'],['Claude Code',claude,'已断开'],
  ]) {
    fireEvent.click(screen.getByRole('button',{name:client}))
    expect(screen.getByRole('group',{name:client})).toBeTruthy()
    expect(screen.queryByRole('heading',{name:client})).toBeNull()
    expect(container.textContent).toContain(status)
    expect(container.textContent).not.toContain('在线')
    expect(container.textContent).not.toContain('untrusted-private')
    expect(container.querySelector('pre')?.textContent).toBe(config)
    fireEvent.click(screen.getByRole('button',{name:'复制模板'}))
    await waitFor(()=>expect(screen.getByRole('button',{name:'复制模板'}).getAttribute('data-status')).toBe('success'))
    expect(copy).toHaveBeenLastCalledWith(config)
  }
  expect(copy.mock.calls).toHaveLength(2)
  expect(screen.getByText('原文未授权')).toBeTruthy()
})

test('read-only desktop copies each checked-in template without claiming a live connection',async()=>{
  const writeText=vi.fn(async(_text:string)=>{})
  vi.stubGlobal('navigator',Object.create(navigator,{clipboard:{value:{writeText}}}))
  try {
    const {container}=render(<ClientTemplates/>)
    for(const [client,config] of [['Codex',codex],['Claude Code',claude]]){
      fireEvent.click(screen.getByRole('button',{name:client}))
      expect(container.textContent).not.toContain('在线')
      expect(screen.getByText('连接未确认').querySelector('svg')).toBeTruthy()
      expect(container.querySelector('pre')?.textContent).toEqual(config)
      fireEvent.click(screen.getByRole('button',{name:'复制模板'}))
      await waitFor(()=>expect(screen.getByRole('button',{name:'复制模板'}).getAttribute('data-status')).toBe('success'))
      expect(writeText).toHaveBeenLastCalledWith(config)
    }
    expect(screen.queryByText('Cursor')).toBeNull()
    writeText.mockRejectedValueOnce(new Error('private-host-diagnostic'))
    fireEvent.click(screen.getByRole('button',{name:'复制模板'}))
    await screen.findByText('剪贴板不可用')
    expect(container.textContent).not.toContain('private-host-diagnostic')
    expect(screen.getByRole('button',{name:'复制模板'}).getAttribute('data-status')).toBe('error')
    fireEvent.click(screen.getByRole('button',{name:'选中模板'}))
    expect(window.getSelection()?.toString()).toBe(claude)
  } finally {
    vi.unstubAllGlobals()
  }
})

test('a denied client never displays a grant even if the service includes a source flag',async()=>{
  const access={configured:true,connection:'denied',handshake:true,source:true,skill:'absent'} as const
  render(<IntegrationsPage context={context} host={{copy:async()=>{},
    read:async()=>({...context,clients:{codex:access,claude:access}})}}/>)
  await screen.findByText('已配置 · 权限不足')
  expect(screen.getByText('原文未授权')).toBeTruthy()
})

test('external query setup keeps local chat options out of the skill',async({onTestFinished})=>{
  onTestFinished(()=>{
    vi.unstubAllGlobals()
    Reflect.deleteProperty(document,'fonts')
    Reflect.deleteProperty(HTMLElement.prototype,'scrollTo')
  })
  HTMLElement.prototype.scrollTo=vi.fn()
  vi.stubGlobal('ResizeObserver',class{observe(){} unobserve(){} disconnect(){}})
  vi.stubGlobal('matchMedia',()=>({matches:true,addEventListener(){},removeEventListener(){}}))
  Object.defineProperty(document,'fonts',{configurable:true,value:{ready:Promise.resolve()}})
  render(<ClientTemplates workspaceUI/>)
  expect(screen.getByText('本地 MCP 服务')).toBeTruthy()
  expect(screen.queryByText('本地模型')).toBeNull()
  fireEvent.click(screen.getByRole('button',{name:'查看技能'}))
  await screen.findByRole('dialog')
  const copy=vi.fn(async(_text:string)=>{})
  vi.stubGlobal('navigator',Object.assign(Object.create(navigator),{clipboard:{writeText:copy}}))
  fireEvent.click(screen.getByRole('button',{name:'复制技能'}))
  await waitFor(()=>expect(copy).toHaveBeenCalled())
  expect(copy.mock.calls[0][0]).toContain('triai query --json')
  expect(copy.mock.calls[0][0]).toContain('triai_context')
  expect(copy.mock.calls[0][0]).not.toContain('## 桌面操作')
})
