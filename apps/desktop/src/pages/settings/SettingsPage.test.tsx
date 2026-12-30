import { act, cleanup, fireEvent, render, screen } from '@testing-library/react'
import { afterEach, expect, test, vi } from 'vitest'
import { SettingsPage, useReadingPreferences, type SettingsHost } from './SettingsPage'
import { App } from '../../App'
import { createFixture } from '../../api/fixture'
import { navigate } from '../../navigation/routes'
import { sampleHost } from '../overview/sampleHost'

afterEach(()=>{
  cleanup()
  vi.restoreAllMocks()
  localStorage.removeItem('triai.reading.1')
  history.replaceState(null,'','/')
})
const context={workspace:'fixture',release:'38ac91f'}
const access={...context,connected:true,generation:'g',canRevoke:true,readSource:true}
function Settings({host}:{host:SettingsHost}) {
  useReadingPreferences()
  return <SettingsPage context={context} host={host}/>
}
test('reading options survive reopening and failed persistence retains the previous value',async()=>{
  const host={read:async()=>access}
  const view=render(<Settings host={host}/>)
  expect(screen.getByRole('heading',{name:'本机阅读偏好'}).textContent).toBe('阅读偏好')
  await screen.findByText(/原文已授权/)
  fireEvent.click(screen.getByLabelText('放大正文'))
  view.unmount()
  render(<Settings host={host}/>)
  await screen.findByText(/原文已授权/)
  const font=screen.getByRole('switch',{name:'放大正文'})
  expect(font.getAttribute('aria-checked')).toBe('true')
  expect(document.documentElement.hasAttribute('data-large-reading')).toBe(true)
  vi.spyOn(Storage.prototype,'setItem').mockImplementation(()=>{throw Error()})
  fireEvent.click(font)
  expect(font.getAttribute('aria-checked')).toBe('true')
  expect(screen.getByRole('alert').textContent).toBe('保存失败')
  expect(screen.getByRole('alert').querySelector('svg')).toBeTruthy()
})
test('revocation requires confirmation, and denial preserves the original grant',async()=>{
  const revoke=vi.fn(async()=>{throw Error()})
  render(<Settings host={{read:async()=>access,revoke}}/>)
  fireEvent.click(await screen.findByRole('button',{name:'撤销工作区授权'}))
  const warning=screen.getByText('将关闭工作区 fixture 及受限原文。')
  expect(screen.getByRole('button',{name:'确认撤销'}).getAttribute('aria-describedby')).toBe(warning.id)
  fireEvent.click(screen.getByRole('button',{name:'取消'}))
  expect(screen.queryByRole('button',{name:'确认撤销'})).toBeNull()
  expect(revoke).not.toHaveBeenCalled()
  fireEvent.click(screen.getByRole('button',{name:'撤销工作区授权'}))
  fireEvent.click(screen.getByText('确认撤销'))
  expect((await screen.findByRole('alert')).textContent).toBe('撤销未确认')
  expect(revoke).toHaveBeenCalledWith({...context,generation:'g'},expect.anything())
  expect(screen.getByText(/原文已授权/)).toBeTruthy()
})
test('revocation from a second pane immediately removes the pinned archive and prevents history reopening',async()=>{
  const workspaceHost=sampleHost()
  navigate({page:'honey',context,selection:'1000'})
  const {container}=render(<App workspaceHost={workspaceHost} service={createFixture()}/>)
  const buttons=await screen.findAllByText('查看原文')
  fireEvent.click(buttons[0])
  await screen.findByText(/字节/)
  expect(container.querySelector('mark')?.textContent).toContain('fn publish')
  await act(async()=>workspaceHost.settings!.revoke!({...context,generation:'1'},new AbortController().signal))
  expect(container.textContent).not.toContain('fn publish')
  act(()=>navigate({page:'honey',context,selection:'1001'}))
  expect(screen.getByRole('alert').textContent).toContain('工作区授权已撤销')
  expect(container.querySelector('mark')).toBeNull()
})
