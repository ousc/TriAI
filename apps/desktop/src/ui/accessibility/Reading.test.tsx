import {afterEach,expect,test} from 'vitest'
import {cleanup,fireEvent,render,screen} from '@testing-library/react'
import {Announcement,ResultAnnouncement,TextAlternative} from './Reading'
afterEach(cleanup)
test('repeated status leaves the live node unchanged and collapsed content is not focusable',()=>{
  const content=(text:string)=><>
    <Announcement text={text}/>
    <TextAlternative label="查看文本"><button>事件详情</button></TextAlternative>
  </>
  const view=render(content('已载入 2 条事件'))
  const status=screen.getByText('已载入 2 条事件')
  expect(status.getAttribute('aria-live')).toBe('polite')
  const observer=new MutationObserver(()=>{})
  observer.observe(status,{childList:true,characterData:true,subtree:true})
  view.rerender(content('已载入 2 条事件'))
  expect(observer.takeRecords()).toHaveLength(0)
  observer.disconnect()
  view.rerender(content('已载入 3 条事件'))
  expect(status.textContent).toBe('已载入 3 条事件')
  expect(screen.queryByText('事件详情')).toBeNull()
  fireEvent.click(screen.getByText('查看文本'))
  const button=screen.getByRole('button',{name:'查看文本'})
  expect(button.getAttribute('aria-controls')).toBe(screen.getByRole('region',{name:'查看文本'}).id)
  fireEvent.click(screen.getByText('查看文本'))
  expect(button.hasAttribute('aria-controls')).toBe(false)
  expect(screen.queryByText('事件详情')).toBeNull()
})

test('result counts leave empty and failure notices alone and do not replay duplicate pages',()=>{
  const view=render(<ResultAnnouncement count={0}/>)
  const live=view.container.querySelector('[aria-live="polite"]')!
  expect(live.textContent).toBe('')
  view.rerender(<ResultAnnouncement count={1}/>)
  expect(live.textContent).toBe('查询结果已显示 1 条')
  const changes=new MutationObserver(()=>{})
  changes.observe(live,{subtree:true,childList:true,characterData:true})
  view.rerender(<ResultAnnouncement count={1}/>)
  expect(changes.takeRecords()).toHaveLength(0)
  view.rerender(<ResultAnnouncement count={2}/>)
  expect(live.textContent).toBe('查询结果已显示 2 条')
  changes.disconnect()
})
