import { selectChoice } from '@/components/ui/selectChoice'
import {cleanup,fireEvent,render,screen,waitFor,within} from '@testing-library/react'
import {afterEach,expect,test} from 'vitest'
import {SampleApp} from '../../SampleApp'
import {pageOrder} from '../index'
import {parseRoute} from '../../navigation/routes'

afterEach(()=>{cleanup();history.replaceState(null,'','/')})
const click = async (name:string|RegExp)=>fireEvent.click(await screen.findByRole('button',{name}))

test('unpublished workspace reaches a pinned release and a search result links to its archived honey',async()=>{
  history.replaceState(null,'','/?scenario=empty#/overview')
  render(<SampleApp/>)
  const nav=within(screen.getByRole('navigation',{name:'工作区功能'}))
  expect(pageOrder).toHaveLength(12)
  expect(nav.getAllByRole('button')).toHaveLength(12)
  await screen.findByText('尚未发布首个版本')
  await click('添加仓库')
  await screen.findByText('尚未绑定仓库。')
  await click('添加仓库')
  await screen.findByRole('heading',{name:'messenger'})
  await click('添加仓库')
  await screen.findByRole('heading',{name:'event-bus'})
  await click('构建首个发布')
  await screen.findByText('当前可查发布')
  const initial=parseRoute(location.hash)?.context
  expect(initial?.release).toBe('38ac91f')
  fireEvent.click(nav.getByRole('button',{name:'搜索'}))
  selectChoice(await screen.findByLabelText('来源'),'code')
  fireEvent.change(screen.getByLabelText('检索内容'),{target:{value:'receive'}})
  await click(/定位片段 receive/)
  await click('查看声明蜜')
  await screen.findByText('关系成立')
  expect(parseRoute(location.hash)?.context).toEqual(initial)
  fireEvent.click(screen.getAllByText('查看原文')[0])
  await screen.findByText(/fn receive/,{exact:false})
  fireEvent.click(screen.getByLabelText('后退'))
  await screen.findByText('查看声明蜜')
  fireEvent.click(screen.getByLabelText('后退'))
  const restored=await screen.findByRole('button',{name:/定位片段 receive/})
  expect((screen.getByLabelText('来源') as HTMLButtonElement).value).toBe('code')
  expect((screen.getByLabelText('检索内容') as HTMLInputElement).value).toBe('receive')
  await waitFor(()=>expect(document.activeElement).toBe(restored))
  expect(location.hash).not.toContain('receive')
})

test('an unauthorized release link cannot fall back to fixture data',async()=>{
  history.replaceState(null,'','/#/overview?workspace=other&release=38ac91f')
  render(<SampleApp/>)
  await screen.findByRole('alert')
  expect(screen.queryByText('当前可查发布')).toBeNull()
  expect(screen.queryByText('重试')).toBeNull()
})
