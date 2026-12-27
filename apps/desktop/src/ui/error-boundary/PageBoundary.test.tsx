import {cleanup,fireEvent,render,screen} from '@testing-library/react'
import {afterEach,expect,test} from 'vitest'
import {diagnose,exportDiagnostics} from '../../api/diagnostics'
import {App} from '../../App'
import {navigate} from '../../navigation/routes'

afterEach(()=>{cleanup();history.replaceState(null,'','/')})
test('a rendering error leaves navigation available, suppresses sensitive details and recovers on explicit retry',async()=>{
  const secret='/private/source.rs private_source TOKEN-PRIVATE'
  const context={workspace:'a',release:'v'}
  navigate({page:'honey',context})
  let fail=true
  render(<App resolve={async()=>context} renderPage={()=>{
    if (fail) throw new TypeError(secret)
    return <p>阅读器已恢复</p>
  }}/>,{onCaughtError:()=>{}})
  expect((await screen.findByRole('alert')).textContent).toBe('页面加载失败。')
  expect(document.body.textContent).not.toMatch(/TYPE_ERROR|RENDER_ERROR|D[0-9]+/)
  expect(screen.getByRole('button',{name:'后退'})).toBeTruthy()
  expect(document.body.textContent).not.toContain(secret)
  expect(exportDiagnostics()).not.toMatch(/private|TOKEN/)
  expect(exportDiagnostics()).toContain('TYPE_ERROR')
  fail=false
  fireEvent.click(screen.getByRole('button',{name:'重新加载页面'}))
  await screen.findByText('阅读器已恢复')
})
test('bounded diagnostics expose only locally generated IDs and closed categories',()=>{
  for (let i=0;i<40;i++) diagnose({request:'secret',name:'secret',stack:'secret'})
  const output=exportDiagnostics()
  expect(JSON.parse(output)).toHaveLength(32)
  expect(output).not.toContain('secret')
  expect(JSON.parse(output)[0]).toEqual({request:expect.stringMatching(/^D[0-9]+$/),category:'RENDER_ERROR'})
})
