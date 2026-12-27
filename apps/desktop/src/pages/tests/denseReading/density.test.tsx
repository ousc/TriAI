import { afterEach, expect, test } from 'vitest'
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react'
import { CallHierarchy } from '../../calls/CallHierarchy'
import { EventTimeline } from '../../calls/EventTimeline'
import { ComparePage } from '../../compare/ComparePage'
import { calls, context, count, events, matrix, pages, size } from './inputs'

afterEach(cleanup)
function scroll(element:HTMLElement,top:number) {
  fireEvent.scroll(element,{target:{scrollTop:top}})
}
function report(view:string,total:number,phase:string,started:number,rows:NodeListOf<Element>) {
  const first=rows.item(0)?.textContent?.slice(0,40)
  const last=rows.item(rows.length-1)?.textContent?.slice(0,40)
  console.info(JSON.stringify({engine:navigator.userAgent,view,total,phase,first,last,mounted:rows.length,
    elapsedMs:Math.round((performance.now()-started)*100)/100}))
  expect(rows.length).toBeGreaterThan(0)
  expect(rows.length).toBeLessThanOrEqual(32)
}

test('dense event lanes and their text alternative mount bounded rows; selection survives both scroll directions',()=>{
  const data=events()
  const start=performance.now()
  const view=render(<EventTimeline context={context} events={data}/>)
  const viewport=screen.getByLabelText('事件泳道')
  const mounted=()=>viewport.querySelectorAll('.time-event')
  report('events',count,'mount',start,mounted())
  expect(mounted()[0].textContent).toContain('e0 ·')
  const moved=performance.now()
  scroll(viewport,1e6)
  report('events',count,'scroll',moved,mounted())
  const last=mounted()[mounted().length-1]
  const label=last.textContent
  expect(label).toContain('e8191 ·')
  fireEvent.click(last)
  scroll(viewport,0)
  expect(viewport.textContent).not.toContain('e8191 ·')
  scroll(viewport,1e6)
  expect(viewport.querySelector('[aria-pressed=true]')?.textContent).toBe(label)
  fireEvent.click(screen.getByText('按文本读取事件'))
  expect(screen.getByLabelText('事件文本列表').querySelectorAll('li')).toHaveLength(32)
  view.rerender(<EventTimeline context={{...context,release:'candidate'}} events={data}/>)
  expect(screen.queryByText(/选中事件 ·/)).toBeNull()
  expect(screen.getByLabelText('事件泳道').querySelector('.time-event')?.textContent).toContain('e0 ·')
})

test('wide cells stay aligned after filtering and swapping releases',async()=>{
  const start=performance.now()
  render(<ComparePage context={context} host={matrix}/>)
  await screen.findByText('api-0')
  const viewport=screen.getByLabelText('差异阅读区')
  const rows=()=>viewport.querySelectorAll('tbody tr')
  report('matrix',count,'mount',start,rows())
  scroll(viewport,1e6)
  expect(screen.getByText('api-8191')).toBeTruthy()
  const filter=performance.now()
  fireEvent.click(screen.getByText('仅看变更'))
  report('matrix',count,'filter',filter,rows())
  expect(rows()[0].querySelector('th')?.textContent).toBe('api-1')
  expect(screen.queryByText('api-2')).toBeNull()
  const swap=performance.now()
  fireEvent.click(screen.getByText('交换版本'))
  await screen.findByText('candidate-1')
  report('matrix',count,'swap',swap,screen.getByLabelText('差异阅读区').querySelectorAll('tbody tr'))
  expect(screen.getByText('candidate-1').closest('button')?.getAttribute('data-column')).toBe('before')
})

test('overlapping pages enumerate each site once, retain selection, and expand a deep branch on demand',async()=>{
  render(<CallHierarchy context={context} host={calls}/>)
  for (let i=1;i<pages;i++) fireEvent.click(await screen.findByText('更多调用'))
  const viewport=screen.getByLabelText('调用列表 root')
  await waitFor(()=>expect(viewport.querySelector('li')?.getAttribute('aria-setsize')).toBe(String(pages*size)))
  const known=new Map<number,string>()
  for (let i=0;i<pages*size+24;i+=24) {
    scroll(viewport,i*40)
    const rows=viewport.querySelectorAll<HTMLButtonElement>('[data-call-path]')
    expect(rows.length).toBeLessThanOrEqual(32)
    for (const row of rows) {
      const index=Number(row.dataset.readIndex)
      expect(row.querySelector('small')?.textContent).toBe('site-f'+index+' · t')
      known.set(index,row.dataset.callPath!)
    }
  }
  expect(new Set(known.values()).size).toBe(pages*size)
  const name='f'+(pages*size-1)
  fireEvent.click(screen.getByText(name))
  scroll(viewport,0)
  expect(viewport.querySelector('[aria-pressed=true]')).toBeNull()
  scroll(viewport,1e6)
  expect(viewport.querySelector('[aria-pressed=true]')?.getAttribute('data-call-path')).toBe(known.get(pages*size-1))
  let next=name
  const started=performance.now()
  for (let depth=0;depth<10;depth++) {
    fireEvent.click(await screen.findByLabelText('展开 '+next))
    next+='.child'
  }
  await screen.findByLabelText('展开 '+next)
  report('calls',pages*size,'expand-10',started,viewport.querySelectorAll(':scope > ul > li'))
},15000)
