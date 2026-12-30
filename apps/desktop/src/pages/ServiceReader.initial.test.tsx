import { selectChoice } from '@/components/ui/selectChoice'
import {act,cleanup,fireEvent,render,screen,within} from '@testing-library/react'
import {afterEach,expect,test} from 'vitest'
import {createService,type Context,type Frame,type Outputs} from '../api/contracts'
import {parseRoute} from '../navigation/routes'
import {ServiceReader} from './ServiceReader'

afterEach(()=>{
  cleanup()
  history.replaceState(null,'','/')
})

const pin={workspace:'sample',release:'p1'}
const context:Context={...pin,rule_version:'triai/1',targets:['7'],snapshots:['1'],changes:[]}
const empty:Outputs['search']={...pin,next_cursor:null,coverage:'complete',items:[]}
type Page='search'|'knowledge'|'calls'

function openReader(page:Page,reply:()=>Promise<unknown>,selection?:string){
  const requests:Frame[]=[]
  const service=createService({protocol:1,async send(frame){
    requests.push(frame)
    return {id:frame.id,result:await reply()}
  }})
  const {container}=render(<ServiceReader context={context} service={service} route={{page,context:pin,selection}}/>)
  return {requests,container}
}

function expectScene(container:HTMLElement,page:Page,state:'initial'|'empty'){
  const variant={search:'mark',knowledge:'honey',calls:'sync'}[page]
  const scene=container.querySelector('.reader-scene')
  expect(scene?.getAttribute('data-page')).toBe(page)
  expect(scene?.getAttribute('data-state')).toBe(state)
  expect(scene?.querySelector('[aria-hidden="true"] .tri-scene-'+variant+'[data-motion="static"]')).toBeTruthy()
  expect(container.querySelector('.reader-loader')).toBeNull()
}

function lexicalSearch(){
  selectChoice(screen.getByLabelText('检索方式'),'text')
  fireEvent.change(screen.getByLabelText('检索内容'),{target:{value:' lookup '}})
  fireEvent.click(screen.getByRole('button',{name:'词法搜索'}))
}

test('lexical search distinguishes two identically named symbols on the pinned release',async()=>{
  const result:Outputs['search']={...empty,items:[
    {entity:'256',label:'lookup',kind:'symbol',score:1,source:'text'},
    {entity:'257',label:'lookup',kind:'symbol',score:0.9,source:'text'},
  ]}
  const {container,requests}=openReader('search',async()=>result)
  expectScene(container,'search','initial')
  expect(requests).toHaveLength(0)
  lexicalSearch()
  const rows=within(await screen.findByRole('list',{name:'检索候选'})).getAllByRole('listitem')
  expect(requests).toHaveLength(1)
  expect(requests[0].op).toBe('search')
  expect(requests[0].args).toEqual({...pin,mode:'text',text:'lookup'})
  expect(screen.getByRole('heading',{name:'词法候选 · lookup'})).toBeTruthy()
  expect(container.querySelector('.reader-scene, .reader-loader')).toBeNull()
  expect(rows).toHaveLength(2)
  rows.forEach((row,i)=>{
    const item=within(row)
    const label=item.getByText('lookup · symbol · '+result.items[i].entity+' · 词法')
    for(const name of ['查看调用','查找引用']){
      expect(item.getByRole('button',{name}).getAttribute('aria-describedby')).toBe(label.id)
    }
  })
  fireEvent.click(within(rows[1]).getByRole('button',{name:'查看调用'}))
  expect(parseRoute(location.hash)).toEqual({page:'calls',selection:'257',context:pin})
  expect(location.hash).not.toContain('lookup')
})

test('in-flight search keeps a single reading notice and a decorative loader until confirmed empty',async()=>{
  let finish!:()=>void
  const pending=new Promise<void>(resolve=>{finish=resolve})
  const {container}=openReader('search',async()=>{await pending;return empty})
  lexicalSearch()
  expect(screen.getByText('正在读取…')).toBeTruthy()
  expect(screen.getByRole('button',{name:'取消读取'})).toBeTruthy()
  expect(container.querySelector('.reader-loader[aria-hidden="true"] [class~="motion-safe:animate-spin"][class~="motion-reduce:animate-none"]')).toBeTruthy()
  expect(container.querySelector('.reader-scene')).toBeNull()
  expect(screen.queryByText('没有匹配项')).toBeNull()
  await act(async()=>{finish()})
  await screen.findByText('没有匹配项')
  expectScene(container,'search','empty')
  expect(screen.queryByText('正在读取…')).toBeNull()
})

test('unknown search coverage never shows a confirmed empty scene',async()=>{
  const {container}=openReader('search',async()=>({...empty,coverage:'unknown'}))
  lexicalSearch()
  await screen.findByText('覆盖范围未知')
  expect(container.querySelector('.reader-scene, .reader-loader')).toBeNull()
  expect(screen.queryByText('没有匹配项')).toBeNull()
})

for(const page of ['knowledge','calls'] as const){
  test(page+' waits for a selected entity before requesting rows',()=>{
    const {container,requests}=openReader(page,async()=>empty)
    expectScene(container,page,'initial')
    expect(requests).toHaveLength(0)
    expect(screen.getByRole('button',{name:'搜索实体'})).toBeTruthy()
  })

  test(page+' uses the local illustration when the selected entity has no rows',async()=>{
    const {container,requests}=openReader(page,async()=>empty,'256')
    await screen.findByText('没有匹配项')
    expectScene(container,page,'empty')
    expect(requests.map(frame=>frame.op)).toEqual([page==='knowledge'?'references':'calls'])
  })
}
