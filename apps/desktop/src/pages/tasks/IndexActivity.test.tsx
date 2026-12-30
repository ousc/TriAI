import {cleanup,fireEvent,render,screen} from '@testing-library/react'
import {afterEach,expect,test} from 'vitest'
import {IndexActivity} from './IndexActivity'

afterEach(cleanup)

test('the idle footer shows readiness without a service or an empty task menu',()=>{
  const {rerender}=render(<IndexActivity activity={{text:'',running:false}}/>)
  expect(screen.getByRole('contentinfo').textContent).toBe('就绪')
  rerender(<IndexActivity workspace="alpha" total={0} activity={{text:'后台任务',running:false}}/>)
  expect(screen.getByRole('contentinfo').textContent).toBe('就绪')
  expect(screen.queryByRole('button')).toBeNull()
  rerender(<IndexActivity activity={{text:'待确认仓库',detail:<p>待确认仓库</p>,running:false}}/>)
  expect(screen.queryByRole('button')).toBeNull()
})

test('progress and errors remain accessible and an empty queue closes the menu',()=>{
  const {rerender}=render(<IndexActivity activity={{text:'正在构建索引',running:true}}/>)
  expect(screen.getByRole('progressbar')).toBeTruthy()
  fireEvent.click(screen.getByRole('button',{name:'正在构建索引'}))
  expect(screen.getByRole('dialog')).toBeTruthy()
  rerender(<IndexActivity activity={{text:'',running:false}}/>)
  expect(screen.queryByRole('dialog')).toBeNull()
  rerender(<IndexActivity activity={{text:'索引失败',running:false,error:true}}/>)
  expect(screen.getByRole('button',{name:'索引失败'})).toBeTruthy()
  expect(screen.queryByRole('dialog')).toBeNull()
})
