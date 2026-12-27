import {act,cleanup,fireEvent,render,screen,waitFor} from '@testing-library/react'
import {afterEach,expect,test} from 'vitest'
import {DecisionForm,type DecisionHost} from './DecisionForm'
import {DiffPages} from '../../components/kokonutui/ai-diff-review'

afterEach(()=>{
  cleanup()
  document.documentElement.removeAttribute('data-reduce-motion')
})
const target={workspace:'w',release:'a',revision:'1',snapshot:'2',fragment:'3',claim:'4',item:'5',task:'6'}
const props={target,original:'旧约定',proposal:'新约定',allowed:['confirm'] as const}
const receipt={workspace:'w',parent:'a',release:'b',decision:'7'}

test.each([true,false])('only a verified receipt gets the success transition, valid=%s',async valid=>{
  let finish!:()=>void
  const host:DecisionHost={
    check:async candidate=>({...candidate,allowed:['confirm']}),
    submit:()=>new Promise(resolve=>{finish=()=>resolve(valid?receipt:{...receipt,parent:'other'})}),
  }
  const view=render(<DecisionForm {...props} host={host}/>)
  fireEvent.change(screen.getByLabelText('审核理由'),{target:{value:'符合约定'}})
  fireEvent.click(screen.getByRole('button',{name:'确认'}))
  await waitFor(()=>expect(finish).toBeTypeOf('function'))
  expect(view.container.querySelector('.tri-review-receipt')).toBeNull()
  await act(async()=>{finish()})
  const status=await screen.findByText(valid?/已记录决定/:/提交未确认/)
  expect(status.classList.contains('tri-review-receipt')).toBe(valid)
  view.rerender(<DecisionForm {...props} host={host} target={{...target,release:'b'}}/>)
  expect(status.isConnected).toBe(false)
  expect(screen.queryByText(/已记录决定/)).toBeNull()
})

test('expansion and paging retain focus, ignore collapsed content and honor both motion preferences',()=>{
  const view=render(<details><summary>全文</summary>
    <DiffPages label="原文" type="before" text={'文'.repeat(4096)+'尾'}/>
  </details>)
  const guard=':root:not([data-reduce-motion]) details[open] .tri-diff-fragment > [data-diff]'
  expect(document.querySelector(guard)).toBeNull()
  fireEvent.click(screen.getByText('全文'))
  const first=document.querySelector(guard)!
  const panel=view.container.querySelector<HTMLElement>('[tabindex="0"]')!
  panel.focus()
  fireEvent.keyDown(panel,{key:'End'})
  expect(first.isConnected).toBe(false)
  expect(document.querySelector(guard)?.textContent).toBe('尾')
  expect(document.activeElement).toBe(panel)
  document.documentElement.setAttribute('data-reduce-motion','')
  expect(document.querySelector(guard)).toBeNull()
  expect(panel.textContent).toBe('尾')
  expect(document.activeElement).toBe(panel)
})
