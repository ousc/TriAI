import {cleanup, fireEvent, render, screen} from '@testing-library/react'
import {afterEach,expect,test} from 'vitest'
import {ImpactPage,type ImpactHost,type ImpactReason} from './ImpactPage'
import {parseRoute} from '../../navigation/routes'
const context = {workspace:'w',release:'r2'}
afterEach(()=>{cleanup();history.replaceState(null,'','/')})
const first:ImpactReason = {
  repository:'client',module:'api',location:'read:14',old_use:'6',reason:'字段变化',kind:'direct',honey_id:'h1',
  migration:{
    before:{release:'r1',honey:'c1',label:'允许空值'},after:{release:'r2',honey:'c2',label:'禁止空值'},
    counterexample:'null',alternatives:[
      {target:'newA',status:'missing',opinions:[]},
      {target:'newB',status:'conflict',opinions:[
        {release:'r2',honey:'c3',label:'替换'},{release:'r2',honey:'c4',label:'保留'},
      ]},
    ],
  },
}
function host(items:ImpactReason[]):ImpactHost {
  return {changes:()=>['patch'],read:async()=>({...context,items,coverage:'partial',next_cursor:null})}
}
test('groups uses without merging repositories and keeps all reasons, migration conflicts and original clauses',async()=>{
  render(<ImpactPage context={context} host={host([first,{...first,reason:'返回值变化',kind:'review',honey_id:'h2'},
    {...first,repository:'other',location:'write:15',kind:'potential',migration:undefined}])}/>)
  await screen.findByText('使用点 · 已载入 2')
  fireEvent.click(screen.getByText('read:14 · 原因 2'))
  expect(screen.getByText('直接影响 · 字段变化')).toBeTruthy()
  expect(screen.getByText('待复核 · 返回值变化')).toBeTruthy()
  expect(screen.getByText('缺少意见')).toBeTruthy()
  expect(screen.getByText('意见冲突')).toBeTruthy()
  expect(screen.getByText('null')).toBeTruthy()
  fireEvent.click(screen.getByRole('button',{name:'原条款 · r1'}))
  expect(parseRoute(location.hash)).toEqual({page:'honey',context:{...context,release:'r1'},selection:'c1'})
  fireEvent.click(screen.getByText('保留 · r2'))
  expect(parseRoute(location.hash)?.selection).toBe('c4')
})
test('unknown scope is not zero impact', async()=>{
  render(<ImpactPage context={context} host={host([])}/>)
  await screen.findByText(/影响范围未知/)
  expect(screen.queryByText(/^使用点 ·/)).toBeNull()
})
test('the loaded count distinguishes a page from the complete result',async()=>{
  const read:ImpactHost['read']=async ({cursor})=>({...context,coverage:'complete',
    items:cursor ? [{...first,old_use:'7'}] : [first],next_cursor:cursor ? null : 'next'})
  render(<ImpactPage context={context} host={{...host([]),read}}/>)
  await screen.findByText('使用点 · 已载入 1')
  fireEvent.click(screen.getByRole('button',{name:'更多使用点'}))
  await screen.findByText('使用点 · 2')
})
test('a missing selection is distinct from a release without changes',()=>{
  const view=render(<ImpactPage context={context} host={host([])} selection="removed"/>)
  expect(screen.getByText('变更集不可用')).toBeTruthy()
  view.rerender(<ImpactPage context={context} host={{...host([]),changes:()=>[]}} selection="removed"/>)
  expect(screen.getByText('暂无变更集')).toBeTruthy()
})
