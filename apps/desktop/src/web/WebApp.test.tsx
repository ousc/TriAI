import {afterEach,expect,test,vi} from 'vitest'
import {cleanup,render,screen} from '@testing-library/react'
import {PreviewShell} from '../ui/layout/PreviewShell'
import {WebApp} from './WebApp'
import {command} from './http'

afterEach(()=>{
  cleanup()
  vi.unstubAllEnvs()
  vi.unstubAllGlobals()
})

test('the web login shows a download link and the same-origin gateway',()=>{
  vi.stubEnv('MODE','web')
  vi.stubEnv('VITE_TRIAI_OFFLINE','0')
  render(<WebApp/>)
  expect(screen.getByRole('main',{name:'TriAI'})).toBeTruthy()
  expect(screen.getByRole('heading',{name:'TriAI'})).toBeTruthy()
  const link=screen.getByRole('link',{name:'下载客户端'})
  expect(link.getAttribute('href')).toBe('https://github.com/ousc/TriAI/releases')
  expect(link.getAttribute('rel')).toContain('noopener')
  const address=screen.getByLabelText('服务地址') as HTMLInputElement
  expect(address.readOnly).toBe(true)
  expect(address.value).toBe(location.origin+'/mcp')
})

test('the web transport refuses to send the bearer token outside /mcp',async()=>{
  vi.stubEnv('MODE','web')
  const request=vi.fn()
  vi.stubGlobal('fetch',request)
  for(const endpoint of ['https://elsewhere.invalid/mcp',location.origin+'/other']){
    await expect(command('connect',{endpoint,workspace:'example',attempt:'abc',token:'private'})).rejects.toBe('FORBIDDEN')
  }
  expect(request).not.toHaveBeenCalled()
})

test('only the browser workspace has a download action in the sidebar',()=>{
  const props={current:'overview',onNavigate:vi.fn()}
  const {rerender}=render(<PreviewShell {...props}/>)
  expect(screen.getByLabelText('TriAI').textContent).toBe('TriAI')
  expect(screen.queryByRole('link',{name:'下载客户端'})).toBeNull()
  rerender(<PreviewShell {...props} browser/>)
  expect(screen.getByLabelText('TriAI').textContent).toBe('TriAI')
  expect(screen.getByRole('link',{name:'下载客户端'}).closest('.preview-bottom')).toBeTruthy()
})

test('a static deployment does not present an unavailable gateway or request credentials',()=>{
  vi.stubEnv('VITE_TRIAI_OFFLINE','1')
  render(<WebApp/>)
  expect(screen.queryByRole('textbox')).toBeNull()
  expect(screen.queryByLabelText('远程访问令牌')).toBeNull()
  expect(screen.getByRole('button',{name:'打开知识包'})).toBeTruthy()
  expect(screen.getByRole('link',{name:'下载客户端'}).getAttribute('href')).toBe('https://github.com/ousc/TriAI/releases')
})
