import { afterEach, expect, test, vi } from 'vitest'
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react'
import { ServiceError } from '../../api/contracts'
import { RepositoryList, type RepositoryHost } from './RepositoryList'

afterEach(cleanup)
const repo = {id:'r1',name:'code',path:'授权目录 / 中文项目'}
const empty = {revision:'0',repositories:[]}
const linked = {revision:'1',repositories:[repo]}
function host(): RepositoryHost {
  return {
    async list() { return empty },
    async pickDirectory() { return 'staged' },
    async bind() { return {catalog:linked,id:'r1',status:'added'} },
    async unbind() { return {revision:'2',repositories:[]} },
  }
}
const click = (name:string) => fireEvent.click(screen.getByRole('button',{name}))

test('select a directory, cancel unbinding then confirm by repository identity only', async () => {
  const adapter = host()
  const bind = vi.spyOn(adapter,'bind')
  const unbind = vi.spyOn(adapter,'unbind')
  render(<RepositoryList host={adapter}/>)
  await screen.findByText('尚未绑定仓库。')
  expect(screen.getAllByRole('button',{name:'添加仓库'})).toHaveLength(1)
  click('添加仓库')
  expect(await screen.findByText(repo.path)).toBeTruthy()
  expect(screen.queryByText('尚未绑定仓库。')).toBeNull()
  expect(bind.mock.calls[0][0]).toEqual({revision:'0',handle:'staged'})
  click('解除绑定 code')
  expect(screen.getByText('从工作区移除 code，保留源文件和历史快照。')).toBeTruthy()
  click('取消')
  expect(unbind).not.toHaveBeenCalled()
  click('解除绑定 code')
  click('确认解除绑定')
  await screen.findByText('尚未绑定仓库。')
  expect(unbind.mock.calls[0][0]).toEqual({id:'r1',revision:'1'})
  expect(location.hash).not.toContain(repo.path)
})

test('a duplicate highlights and focuses the existing row', async () => {
  const adapter = host()
  adapter.list = async () => linked
  adapter.bind = async () => ({catalog:linked,id:repo.id,status:'duplicate'})
  render(<RepositoryList host={adapter}/>)
  await screen.findByText(repo.path)
  click('添加仓库')
  await screen.findByText('仓库已绑定')
  expect(screen.getAllByRole('listitem')).toHaveLength(1)
  await waitFor(() => expect(document.activeElement).toBe(screen.getByRole('listitem')))
})

test.each(['cancel','denied'])('directory picker %s leaves the authorized list intact', async kind => {
  const adapter = host()
  adapter.list = async () => linked
  adapter.pickDirectory = async () => {
    if (kind === 'denied') throw new ServiceError('FORBIDDEN')
    return null
  }
  const bind = vi.spyOn(adapter,'bind')
  render(<RepositoryList host={adapter}/>)
  await screen.findByText(repo.path)
  click('添加仓库')
  await waitFor(() => expect(screen.getByRole('button',{name:'添加仓库'}).hasAttribute('disabled')).toBe(false))
  if (kind === 'denied') expect(screen.getByRole('alert').textContent).toContain('未获授权')
  expect(bind).not.toHaveBeenCalled()
  expect(screen.getByText(repo.path)).toBeTruthy()
})

test('leaving the page invalidates an open picker', async () => {
  const adapter = host()
  let finish!: (handle:string) => void
  adapter.pickDirectory = () => new Promise<string>(resolve => { finish = resolve })
  const bind = vi.spyOn(adapter,'bind')
  const app = render(<RepositoryList host={adapter}/>)
  await screen.findByText('尚未绑定仓库。')
  click('添加仓库')
  app.unmount()
  finish('stale')
  await Promise.resolve()
  expect(bind).not.toHaveBeenCalled()
})

test('switching catalog layouts preserves expanded details and the current selection',async()=>{
  const adapter=host()
  adapter.list=async()=>linked
  render(<RepositoryList host={adapter}/>)
  await screen.findByText(repo.path)
  click('分支与同步 code')
  click('表格视图')
  expect(screen.getByRole('listitem').getAttribute('data-selected')).toBe('true')
  expect(screen.getByText('分支与同步不可用')).toBeTruthy()
  click('卡片视图')
  expect(screen.getByRole('button',{name:'分支与同步 code'}).getAttribute('aria-expanded')).toBe('true')
})
