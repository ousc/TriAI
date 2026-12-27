import { afterEach, expect, test } from 'vitest'
import { act, fireEvent, screen, waitFor } from '@testing-library/react'
import { reset, start } from './driver'
import { navigate } from '../../src/navigation/routes'

afterEach(reset)
const context={workspace:'fixture',release:'38ac91f'}
test('empty workspace navigates to registration without inventing a release',async()=>{
  const d=start('bootstrap',{page:'overview'},'unpublished')
  await d.step('first release missing',async()=>{await screen.findByText('尚未发布首个版本')})
  await d.step('open repositories',async()=>{
    await d.click('添加仓库')
    await screen.findByRole('button',{name:'解除绑定 messenger'})
    expect(location.hash).toBe('#/repositories')
  })
})

test('a disconnected pinned reader can reconnect without selecting Head',async()=>{
  const old={...context,release:'c41b02e'}
  const d=start('recovery',{page:'overview',context:old},'unavailable')
  await d.step('connection failed',async()=>{await screen.findByRole('button',{name:'重试'})})
  await d.step('restore and retry',async()=>{
    const retry=screen.getByRole('button',{name:'重试'})
    d.restore()
    fireEvent.click(retry)
    await screen.findByText('当前可查发布')
    d.check('overview',old.release)
  })
  await d.step('explicit release switch',async()=>{
    await d.click('切换至新发布')
    await screen.findByText('当前可查发布')
    d.check('overview',context.release)
  })
})

async function journey(name:string) {
  const d=start(name,{page:'search',context})
  await d.step('filter code and read first window',async()=>{
    const field=await screen.findByLabelText('检索内容')
    fireEvent.change(screen.getByLabelText('来源'),{target:{value:'code'}})
    fireEvent.change(field,{target:{value:'fn '}})
    await screen.findByText('加载更多')
    expect(screen.getAllByText('定位片段')).toHaveLength(5)
  })
  await d.step('append second window',async()=>{
    await d.click('加载更多')
    await waitFor(()=>expect(screen.getAllByText('定位片段')).toHaveLength(7))
    expect(screen.queryByText('加载更多')).toBeNull()
  })
  await d.step('open declaration',async()=>{
    fireEvent.click(screen.getAllByText('定位片段')[0])
    await screen.findByText('查看声明蜜')
    d.check('knowledge',context.release)
  })
  await d.step('read archived bytes',async()=>{
    await d.click('查看声明蜜')
    fireEvent.click((await screen.findAllByText('查看原文'))[0])
    await screen.findByText(/字节/)
    expect(document.querySelector('mark')?.textContent).toContain('fn publish')
    d.check('honey',context.release)
  })
  await d.step('revoke and revisit',async()=>{
    await act(async()=>d.host.settings!.revoke!({...context,generation:'1'},new AbortController().signal))
    act(()=>navigate({page:'honey',context,selection:'1001'}))
    expect(screen.getByRole('alert').textContent).toContain('撤销')
    expect(document.querySelector('mark')).toBeNull()
  })
  return d.events
}
test('reset creates independent grants and deterministic final traces',async()=>{
  const run=await journey('reader-1')
  expect(await journey('reader-2')).toEqual(run)
})
test('inject stale overview after pinning a release',async()=>{
  const d=start('stale',{page:'search',context})
  const current=d.host.overview
  d.host.overview=async scope=>({...await current(scope),release:'c41b02e'})
  await d.step('reject stale projection',async()=>{
    await screen.findByLabelText('检索内容')
    await d.click('概览')
    await screen.findByText(/概览读取失败/)
    expect(screen.queryByText('当前可查发布')).toBeNull()
    d.check('overview',context.release)
  })
})
