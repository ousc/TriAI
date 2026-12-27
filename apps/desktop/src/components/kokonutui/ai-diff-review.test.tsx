import {cleanup,fireEvent,render,screen} from '@testing-library/react'
import {afterEach,expect,test} from 'vitest'
import {DiffPages,diffPreview} from './ai-diff-review'

afterEach(cleanup)

test('a large single line keeps bounded DOM, a stable keyboard target and direct end access',()=>{
  const text='量'.repeat(1024*1024)+'终'
  const view=render(<DiffPages label="提议" type="after" text={text}/>)
  const panel=view.container.querySelector<HTMLElement>('[tabindex="0"]')!
  expect(panel.textContent?.length).toBe(4096)
  panel.focus()
  fireEvent.keyDown(panel,{key:'End',isComposing:true})
  expect(screen.getByRole('status').textContent).toBe('1 / 257')
  fireEvent.keyDown(panel,{key:'End'})
  expect(panel.textContent).toBe('终')
  expect(document.activeElement).toBe(panel)
  fireEvent.click(screen.getByRole('button',{name:'下一段'}))
  expect(panel.textContent).toBe('终')
  fireEvent.keyDown(panel,{key:'ArrowLeft'})
  expect(screen.getByRole('status').textContent).toBe('256 / 257')
  view.rerender(<DiffPages label="提议" type="after" text={'新'.repeat(8500)}/>)
  expect(screen.getByRole('status').textContent).toBe('1 / 3')
  expect(panel.textContent).toBe('新'.repeat(4096))
})

test('paging preserves CRLF, emoji and every source character',()=>{
  expect(diffPreview('a'.repeat(159)+'🐝尾')).toBe('a'.repeat(159)+'…')
  const text='一'.repeat(4095)+'🐝'+'二'.repeat(4094)+'\r\n末行'
  const view=render(<DiffPages label="原文" type="before" text={text}/>)
  const next=screen.getByRole('button',{name:'下一段'})
  const part=()=>view.container.querySelector('[data-diff]')!.textContent!
  const first=part()
  fireEvent.keyDown(next,{key:'ArrowRight'})
  const second=part()
  expect(second.startsWith('🐝')).toBe(true)
  fireEvent.click(next)
  expect(part()).toBe('\r\n末行')
  expect(first+second+part()).toBe(text)
  fireEvent.keyDown(next,{key:'Home'})
  expect(part()).toBe(first)
})
