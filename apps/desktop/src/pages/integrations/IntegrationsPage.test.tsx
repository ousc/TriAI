import { afterEach, expect, test, vi } from 'vitest'
import { cleanup, fireEvent, render, screen } from '@testing-library/react'
import { ClientTemplates, IntegrationsPage, type IntegrationHost } from './IntegrationsPage'
import codex from '../../../../../integrations/clients/codex.toml?raw'
import claude from '../../../../../integrations/clients/claude-code.json?raw'
import cursor from '../../../../../integrations/clients/cursor.json?raw'

afterEach(cleanup)
const context={workspace:'w',release:'r'}
test('failed client checks can retry without exposing service diagnostics',async()=>{
  const access={configured:true,connection:'connected',handshake:true,source:true,skill:'workspace'} as const
  const read=vi.fn(async()=>({...context,clients:{codex:access,claude:access,cursor:access}}))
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
    cursor:{...access,connection:'denied',handshake:true,source:true},
  }})}
  const {container}=render(<IntegrationsPage context={context} host={host}/>)
  await screen.findByText(/连接未确认/)
  for (const [client,config,status] of [
    ['Codex',codex,'连接未确认'],['Claude Code',claude,'已断开'],['Cursor',cursor,'权限不足'],
  ]) {
    fireEvent.click(screen.getByRole('button',{name:client}))
    expect(screen.getByRole('group',{name:client})).toBeTruthy()
    expect(screen.queryByRole('heading',{name:client})).toBeNull()
    expect(container.textContent).toContain(status)
    expect(container.textContent).not.toContain('在线')
    expect(container.textContent).not.toContain('untrusted-private')
    expect(container.querySelector('pre')?.textContent).toBe(config)
    fireEvent.click(screen.getByRole('button',{name:'复制模板'}))
    await screen.findByText('已复制')
    expect(copy).toHaveBeenLastCalledWith(config)
  }
  expect(copy.mock.calls).toHaveLength(3)
  expect(screen.getByText('原文未授权')).toBeTruthy()
})

test('read-only desktop copies each checked-in template without claiming a live connection',async()=>{
  const writeText=vi.fn(async(_text:string)=>{})
  vi.stubGlobal('navigator',Object.create(navigator,{clipboard:{value:{writeText}}}))
  try {
    const {container}=render(<ClientTemplates/>)
    for(const [client,config] of [['Codex',codex],['Claude Code',claude],['Cursor',cursor]]){
      fireEvent.click(screen.getByRole('button',{name:client}))
      expect(container.textContent).not.toContain('在线')
      expect(screen.getByText('连接未确认').querySelector('svg')).toBeTruthy()
      expect(container.querySelector('pre')?.textContent).toEqual(config)
      fireEvent.click(screen.getByRole('button',{name:'复制模板'}))
      await screen.findByText('已复制')
      expect(writeText).toHaveBeenLastCalledWith(config)
    }
    writeText.mockRejectedValueOnce(new Error('private-host-diagnostic'))
    fireEvent.click(screen.getByRole('button',{name:'复制模板'}))
    await screen.findByText('剪贴板不可用')
    expect(container.textContent).not.toContain('private-host-diagnostic')
    expect(screen.queryByText('已复制')).toBeNull()
  } finally {
    vi.unstubAllGlobals()
  }
})
