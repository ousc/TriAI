import { act,cleanup,fireEvent,render,screen } from '@testing-library/react'
import { afterEach, expect, test, vi } from 'vitest'
import { ServiceError } from '../../api/contracts'
import { ReviewPage, type Candidate, type Group, type ReviewHost } from './ReviewPage'
import { DecisionHistory } from './DecisionHistory'
import type { DecisionHost } from './DecisionForm'

afterEach(cleanup)
const context={workspace:'w',release:'old'}
const scope={snapshot:'1',fragment:'2',claim:'3'}
const a:Candidate={id:'a',task:'4',proposal:'甲',status:'rejected',r68:true,allowed:[],history:[]}
const b:Candidate={...a,id:'b',proposal:'乙',status:'pending',r68:false,allowed:['confirm','reject']}
const group:Group={...scope,title:'相同主张',original:'原文',applicable:true,r69:true,candidates:[a,b],
  certificate:{...scope,id:'cert',members:['a','b']}}
function mount(groups:Group[],decisions?:DecisionHost) {
  const host:ReviewHost={read:async()=>({...context,revision:'rev',groups}),locate:vi.fn(),decisions}
  return render(<ReviewPage context={context} host={host} selection="b"/>)
}
test('R69 requires applicable non-empty certified membership, every direct denial, and a matching scope',async()=>{
  const all={...group,candidates:[a,{...a,id:'b'}]}
  mount([group,{...all,snapshot:'2'},{...all,snapshot:'3',certificate:undefined},
    {...all,snapshot:'4',candidates:[],certificate:{...scope,snapshot:'4',id:'empty',members:[]}},
    {...all,snapshot:'5',certificate:{...group.certificate!,snapshot:'5'}}])
  expect(await screen.findByText(/待审 · b/)).toBeTruthy()
  expect(screen.getAllByText(/已否决 · a/)).toHaveLength(4)
  expect(screen.getAllByText('相同主张')).toHaveLength(5)
  expect(screen.getAllByText(/已排除全部候选/)).toHaveLength(1)
  expect(screen.getByText('完整性证书缺失')).toBeTruthy()
  expect(screen.getByText('证书范围不符')).toBeTruthy()
  expect(screen.getByText('冻结清单为空')).toBeTruthy()
  expect(screen.queryByRole('button',{name:'否决'})).toBeNull()
})
const saved={workspace:'w',parent:'old',release:'new',decision:'d'}
test('a repeated click submits one decision with the immutable identity',async()=>{
  const submit=vi.fn(async()=>saved)
  mount([group],{check:async target=>({...target,allowed:['confirm']}),submit})
  fireEvent.change(await screen.findByLabelText('审核理由'),{target:{value:'同意'}})
  const button=screen.getByRole('button',{name:'确认'})
  fireEvent.click(button);fireEvent.click(button)
  expect(await screen.findByText(/已记录决定/)).toBeTruthy()
  expect(submit).toHaveBeenCalledTimes(1)
  expect(submit).toHaveBeenCalledWith(expect.objectContaining({...context,...scope,revision:'rev',item:'b',task:'4',reason:'同意'}),expect.anything())
  expect(screen.getByText(/待审 · b/)).toBeTruthy()
})
test.each(['FORBIDDEN','STALE_PARENT'] as const)('preserve draft on %s without mutating old records',async code=>{
  const submit=vi.fn(async()=>saved)
  const view=mount([group],{check:async target=>{
    if (code==='FORBIDDEN') throw new ServiceError(code)
    return {...target,revision:'changed',allowed:['confirm']}
  },submit})
  fireEvent.change(await screen.findByLabelText('审核理由'),{target:{value:'草稿'}})
  fireEvent.click(screen.getByRole('button',{name:'确认'}))
  await screen.findByText(code==='FORBIDDEN'?/无权提交/:/草稿已保留/)
  expect(screen.getByDisplayValue('草稿')).toBeTruthy()
  view.unmount()
  expect(submit).not.toHaveBeenCalled()
})
test('exiting during preflight never commits an implicit rejection',async()=>{
  let done!:()=>void
  const submit=vi.fn(async()=>saved)
  const view=mount([group],{check:target=>new Promise(resolve=>{done=()=>resolve({...target,allowed:['reject']})}),submit})
  fireEvent.change(await screen.findByLabelText('审核理由'),{target:{value:'草稿'}})
  fireEvent.click(screen.getByRole('button',{name:'否决'}))
  view.unmount()
  await act(async()=>done())
  expect(submit).not.toHaveBeenCalled()
})
test('withdrawal references a previous independent decision',async()=>{
  const submit=vi.fn(async()=>saved)
  mount([{...group,candidates:[{...b,status:'confirmed',previous:'prior',allowed:['withdraw']}]}],
    {check:async target=>({...target,allowed:['withdraw']}),submit})
  fireEvent.change(await screen.findByLabelText('审核理由'),{target:{value:'假设失效'}})
  fireEvent.click(screen.getByRole('button',{name:'撤回决定'}))
  await screen.findByText(/已记录决定/)
  expect(submit).toHaveBeenCalledWith(expect.objectContaining({action:'withdraw',previous:'prior'}),expect.anything())
})
test('chronological history keeps conflicting reasons, invalid assumptions and the original R80 citation',()=>{
  const locate=vi.fn()
  const citation={...context,release:'prior',fragment:'1',revision:'doc-1',quote:'q',honey_id:'9'}
  const first={sequence:'2',event:'proposal' as const,decision:'方案甲',reason:'原始考虑',discarded:['被否方案乙'],
    counter:['测量记录'],conflict:true,citations:[citation]}
  render(<DecisionHistory context={context} entries={[
    {...first,sequence:'10',event:'reconsideration',invalidAssumption:'条件失效',citations:[]},first,
  ]} locate={locate}/>)
  fireEvent.click(screen.getByText(/决定历史/))
  expect(screen.getAllByRole('listitem')[0].textContent).toContain('修订 2')
  expect(screen.getByText(/待复议/)).toBeTruthy()
  expect(screen.getByText(/设计理由冲突/)).toBeTruthy()
  fireEvent.click(screen.getByText(/查看引文/))
  expect(locate).toHaveBeenCalledWith(citation)
})

test('review preserves exact fragment and proposal text without a write host',async()=>{
  const original='  <b>原文</b>\n  保留缩进'
  const proposal='  <em>提议</em>\n'
  const view=mount([{...group,original,candidates:[{...b,proposal}]}])
  await screen.findByText(/待审 · b/)
  expect(view.container.querySelector('[data-diff="before"]')?.textContent).toBe(original)
  expect(view.container.querySelector('[data-diff="after"]')?.textContent).toBe(proposal)
  expect(screen.queryByRole('group',{name:'审核操作'})).toBeNull()
})
test.each([{...saved,decision:' '},{...saved,release:'old'},{...saved,parent:'other'}])(
  'an invalid receipt leaves the draft locked without reporting success %#',async receipt=>{
    mount([group],{check:async target=>({...target,allowed:['confirm']}),submit:async()=>receipt})
    fireEvent.change(await screen.findByLabelText('审核理由'),{target:{value:'草稿'}})
    fireEvent.click(screen.getByRole('button',{name:'确认'}))
    await screen.findByText('提交未确认')
    expect(screen.queryByText(/已记录决定/)).toBeNull()
    expect(screen.getByDisplayValue('草稿')).toBeTruthy()
    expect(screen.getByRole('button',{name:'确认'}).hasAttribute('disabled')).toBe(true)
  })
