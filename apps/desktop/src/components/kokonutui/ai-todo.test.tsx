import {cleanup,fireEvent,render,screen} from '@testing-library/react'
import {afterEach,expect,test,vi} from 'vitest'
import AITodo, {type TodoItem} from './ai-todo'

afterEach(cleanup)

test('only completed receipts fold and selection belongs to the current job',()=>{
  const select=vi.fn()
  const todos:TodoItem[]=[
    {id:'latest',content:'修订 17 · 更新索引',status:'in_progress',details:'当前索引'},
    {id:'failed',content:'修订 16 · 失败',status:'failed'},
    {id:'cancelled',content:'修订 15 · 已取消',status:'cancelled'},
    {id:'done',content:'修订 14 · 已完成',status:'completed',details:'历史索引'},
  ]
  const {rerender}=render(<AITodo todos={todos} selected="latest" onSelect={select}/>)
  expect(screen.getByText('当前索引')).toBeTruthy()
  expect(screen.queryByText('历史索引')).toBeNull()
  expect(screen.getByText('修订 16 · 失败')).toBeTruthy()
  expect(screen.getByText('修订 15 · 已取消')).toBeTruthy()
  const done=screen.getByRole('button',{name:'已完成 · 1'})
  expect(done.getAttribute('aria-expanded')).toBe('false')
  fireEvent.click(done)
  fireEvent.click(screen.getByRole('button',{name:'修订 14 · 已完成'}))
  expect(select).toHaveBeenCalledWith('done')
  rerender(<AITodo todos={todos} selected="done" onSelect={select}/>)
  expect(screen.getByText('历史索引')).toBeTruthy()
  expect(screen.queryByText('当前索引')).toBeNull()
  fireEvent.click(done)
  expect(screen.queryByText('历史索引')).toBeNull()
})

test('an entirely completed page cannot claim that unloaded jobs are finished',()=>{
  render(<AITodo todos={[{id:'one',content:'修订 10',status:'completed'}]} hasMore onSelect={vi.fn()}/>)
  expect(screen.queryByText(/全部完成/)).toBeNull()
  expect(screen.getByRole('button',{name:'已完成 · 1'})).toBeTruthy()
})
