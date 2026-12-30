import { selectChoice } from '@/components/ui/selectChoice'
import {afterEach,expect,test,vi} from 'vitest'
import {cleanup,fireEvent,render,screen} from '@testing-library/react'
import {ComparePage,type CompareHost,type Difference} from './ComparePage'
import {ServiceError} from '../../api/contracts'
import {parseRoute} from '../../navigation/routes'
import {ContinuityDetail} from './ContinuityDetail'
const context = {workspace:'w',release:'old'}
afterEach(()=>{cleanup();history.replaceState(null,'','/')})
const row:Difference = {
  repository:'api',symbol:'read',relation:'calls',id:'1',status:'added',before:null,after:{value:'notify',honey:'H2'},continuity:[],
}
test('swaps the query direction, retains side-specific sources and distinguishes a withdrawal from missing coverage',async()=>{
  const read = vi.fn<CompareHost['read']>(async input => ({
    ...input,coverage:'complete',next_cursor:null,differences:[
      input.release==='old'?row:{...row,status:'withdrawn',before:row.after,after:null},
      {...row,id:'2',status:'unknown',relation:'field',after:null},
    ],
  }))
  render(<ComparePage context={context} host={{releases:()=>['old','new'],read}}/>)
  await screen.findByText('新增')
  expect(screen.getByText('notify').closest('[data-diff]')?.getAttribute('data-diff')).toBe('add')
  expect(screen.getByText('不可比较')).toBeTruthy()
  expect(screen.getAllByText('未收录')).toHaveLength(3)
  fireEvent.click(screen.getByText('仅看变更'))
  expect(screen.queryByText('不可比较')).toBeNull()
  fireEvent.click(screen.getByText('交换版本'))
  await screen.findByText('撤回')
  expect(screen.getByText('notify').closest('[data-diff]')?.getAttribute('data-diff')).toBe('remove')
  expect(read.mock.calls.map(([req])=>[req.release,req.other_release])).toEqual([['old','new'],['new','old']])
  fireEvent.click(screen.getByText('notify'))
  expect(parseRoute(location.hash)).toEqual({page:'honey',context:{workspace:'w',release:'new'},selection:'H2'})
})
test('a removed release is never retried at head',async()=>{
  const read = vi.fn<CompareHost['read']>().mockRejectedValue(new ServiceError('NO_RELEASE'))
  render(<ComparePage context={context} host={{releases:()=>['old','new'],read}}/>)
  expect((await screen.findByRole('alert')).textContent).toContain('指定发布不可用')
  expect(read).toHaveBeenCalledTimes(1)
})
test('selecting the baseline as target disables swapping and clears the matrix',async()=>{
  const read:CompareHost['read']=async input=>({...input,coverage:'complete',next_cursor:null,differences:[row]})
  render(<ComparePage context={context} host={{releases:()=>['old','new'],read}}/>)
  await screen.findByText('新增')
  expect(screen.getByRole('combobox',{name:'基线'})).toBeTruthy()
  selectChoice(screen.getByRole('combobox',{name:'目标'}),context.release)
  expect(screen.getByText('版本相同')).toBeTruthy()
  expect(screen.queryByText('新增')).toBeNull()
  expect(screen.getByRole('button',{name:'交换版本'}).hasAttribute('disabled')).toBe(true)
})
test('a missing second release does not start a comparison',()=>{
  const read=vi.fn<CompareHost['read']>()
  render(<ComparePage context={context} host={{releases:()=>[context.release],read}}/>)
  expect(screen.getByText('无其他发布')).toBeTruthy()
  expect(screen.getByRole('button',{name:'交换版本'}).hasAttribute('disabled')).toBe(true)
  expect(read).not.toHaveBeenCalled()
})
test('rename, same-name denial and a split keep distinct records and original decisions',()=>{
  render(<ContinuityDetail context={context} records={[
    {from:'read',to:'load',kind:'confirmed',parameters:['signature']},
    {from:'read',to:'read',kind:'rejected',parameters:['same-name'],decision:{release:'new',honey:'D'}},
    {from:'read',to:'loadFast',kind:'candidate',parameters:['score 0.99']},
    {from:'other',kind:'unmatched',parameters:[]},
  ]}/>)
  fireEvent.click(screen.getByText('延续依据 · 4'))
  for (const label of ['人工确认','已否决','候选','未匹配','read → load','read → loadFast','score 0.99']) {
    expect(screen.getByText(label)).toBeTruthy()
  }
  fireEvent.click(screen.getByText('原裁定'))
  expect(parseRoute(location.hash)).toEqual({page:'honey',context:{workspace:'w',release:'new'},selection:'D'})
})

test('a long difference keeps its evidence button separate from keyboard paging',async()=>{
  const text='x'.repeat(65536)+'末'
  const read:CompareHost['read']=async input=>({
    ...input,coverage:'complete',next_cursor:null,
    differences:[{...row,after:{value:text,honey:'H2'}}],
  })
  render(<ComparePage context={context} host={{releases:()=>['old','new'],read}}/>)
  const evidence=await screen.findByRole('button',{name:/calls · 目标 new/})
  expect(evidence.getAttribute('aria-label')!.length).toBeLessThan(200)
  const summary=screen.getByText('全文')
  expect(evidence.contains(summary)).toBe(false)
  fireEvent.click(summary)
  fireEvent.keyDown(screen.getByRole('button',{name:'下一段'}),{key:'End'})
  expect(screen.getByText('末')).toBeTruthy()
  fireEvent.click(evidence)
  expect(parseRoute(location.hash)).toEqual({page:'honey',context:{workspace:'w',release:'new'},selection:'H2'})
})
