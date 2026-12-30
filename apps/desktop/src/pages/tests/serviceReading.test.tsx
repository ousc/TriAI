import { selectChoice } from '@/components/ui/selectChoice'
import {act,cleanup,fireEvent,render,screen,waitFor,within} from '@testing-library/react'
import {afterEach,expect,test,vi} from 'vitest'
import {DesktopApp} from '../../App'
import {navigate,parseRoute} from '../../navigation/routes'
import type {Frame} from '../../api/contracts'
import type {NativeBridge} from '../../api/native'

const pin={workspace:'w',release:'immutable'}
const rule_version='triai/1'
const query='sensitive lookup'
const hit={label:'same',entity:'13',kind:'method',source:'exact',score:1}
const edge={caller:'13',callee:'24',site:'100',honey_id:'shared'}
const button=(name:string)=>screen.getByRole('button',{name})
const back=()=>fireEvent.click(screen.getByLabelText('后退'))
const rowAction=(text:string,name:string)=>within(screen.getByText(text).parentElement!).getByRole('button',{name})
afterEach(()=>{cleanup();vi.unstubAllGlobals();history.replaceState(null,'','/')})

function mount(read:(frame:Frame)=>Promise<unknown>,page:'search'|'calls'='search',targets=['7']){
  const requests:Frame[]=[]
  const bridge:NativeBridge={protocol:1,workspace:'w',generation:'grant',subscribe:()=>()=>{},cancel:async()=>{},
    async send(frame){
      requests.push(frame)
      if(frame.op==='context')return {id:frame.id,result:{...pin,targets,rule_version,snapshots:['3'],changes:[]}}
      if(frame.op==='explain')return {id:frame.id,result:{...pin,rule_version,result:{
        view:'summary',relation:'R18',args:['13','24','101'],member:true,honey_id:'shared',
      }}}
      return read(frame)
    }}
  vi.stubGlobal('triAI',bridge)
  navigate({page,context:pin,selection:page==='calls'?'13':undefined})
  render(<DesktopApp/>)
  return requests
}

const result=(id:string,items:unknown[],next_cursor:string|null=null)=>({id,result:{
  ...pin,items,next_cursor,coverage:'complete',
}})

test('search → calls → summary returns to the exact page, occurrence and action with fresh cursors',async()=>{
  let searches=0,calls=0
  const requests=mount(async frame=>{
    if(frame.op==='search')return frame.args.cursor?
      result(frame.id,[hit]):result(frame.id,[{...hit,kind:'function'}],'s'+(++searches))
    if(frame.op==='calls')return frame.args.cursor?
      result(frame.id,[{...edge,site:'101'}]):result(frame.id,[edge],'c'+(++calls))
    return {id:frame.id,error:'BAD_QUERY'}
  })
  fireEvent.change(await screen.findByLabelText('检索内容'),{target:{value:query}})
  fireEvent.click(button('精确搜索'))
  fireEvent.click(await screen.findByText('加载更多'))
  const method='same · method · 13 · 精确'
  await screen.findByText(method)
  const candidates=screen.getByRole('list',{name:'检索候选'})
  expect(within(candidates).getAllByRole('listitem')).toHaveLength(2)
  for (const name of ['查看调用','查找引用']) {
    const action=rowAction(method,name)
    expect(action.querySelector('svg[aria-hidden="true"]')).toBeTruthy()
    expect(document.getElementById(action.getAttribute('aria-describedby')!)?.textContent).toBe(method)
  }
  fireEvent.click(rowAction(method,'查看调用'))
  fireEvent.click(await screen.findByText('加载更多'))
  const site='13 → 24 101'
  await screen.findByText(site)
  expect(within(screen.getByRole('list',{name:'下游调用'})).getByText(site).tagName).toBe('P')
  expect(screen.getAllByText('查看蜜 shared')).toHaveLength(2)
  fireEvent.click(rowAction(site,'查看蜜 shared'))
  const summary=await screen.findByText('R18(13, 24, 101)')
  expect(summary.tagName).toBe('P')
  expect(parseRoute(location.hash)).toEqual({page:'honey',context:pin,selection:'shared'})
  back()
  await screen.findByText(site)
  const restored=rowAction(site,'查看蜜 shared')
  await waitFor(()=>expect(document.activeElement).toBe(restored))
  expect(restored.getAttribute('aria-current')).toBe('true')
  expect(document.getElementById(restored.getAttribute('aria-describedby')!)?.textContent).toBe(site)
  expect(rowAction('13 → 24 100','查看蜜 shared').hasAttribute('aria-current')).toBe(false)
  back()
  await screen.findByText(method)
  await waitFor(()=>expect(document.activeElement).toBe(rowAction(method,'查看调用')))
  expect((screen.getByLabelText('检索内容') as HTMLInputElement).value).toBe(query)
  expect(decodeURIComponent(location.hash)).not.toContain('sensitive')
  const pages=requests.flatMap(f=>f.op==='calls'||f.op==='search'?[[f.op,f.args.cursor]]:[])
  expect(pages).toEqual([['search',undefined],['search','s1'],['calls',undefined],['calls','c1'],
    ['calls',undefined],['calls','c2'],['search',undefined],['search','s2']])
  for(const frame of requests)expect(frame.args).toMatchObject(pin)
},10000)

test('following another symbol preserves the original symbol target and direction when returning',async()=>{
  const requests=mount(async frame=>{
    if(frame.op!=='calls')return {id:frame.id,error:'BAD_QUERY'}
    const {symbol,direction}=frame.args
    return result(frame.id,[{...edge,caller:direction==='outgoing'?symbol:'33',
      callee:direction==='outgoing'?'24':symbol}])
  },'calls',['7','8'])
  selectChoice(await screen.findByLabelText('构建目标'),'7')
  const first=await screen.findByText('继续追踪')
  expect(fireEvent.keyDown(first,{key:'Enter',keyCode:229})).toBe(false)
  expect(parseRoute(location.hash)?.selection).toBe('13')
  fireEvent.click(first)
  await screen.findByText('24 → 24 100')
  selectChoice(screen.getByLabelText('构建目标'),'8')
  fireEvent.click(button('切换为上游调用'))
  await screen.findByText('33 → 24 100')
  expect(within(screen.getByRole('list',{name:'上游调用'})).getByText('33 → 24 100')).toBeTruthy()
  back()
  await screen.findByText('13 → 24 100')
  await waitFor(()=>expect(document.activeElement).toBe(button('继续追踪')))
  expect((screen.getByLabelText('构建目标') as HTMLButtonElement).value).toBe('7')
  expect(requests.at(-1)?.args).toMatchObject({symbol:'13',target:'7',direction:'outgoing'})
})

test('a pending return read never takes focus from an edit or requests additional pages for a different query',async()=>{
  let count=0
  let settle!:()=>void
  const requests=mount(async frame=>{
    if(frame.op==='calls')return result(frame.id,[edge])
    if(frame.op!=='search')return {id:frame.id,error:'BAD_QUERY'}
    if(frame.args.cursor)return result(frame.id,[hit])
    if(++count===2)await new Promise<void>(resolve=>{settle=resolve})
    return result(frame.id,[{...hit,kind:'type'}],'more')
  })
  fireEvent.change(await screen.findByLabelText('检索内容'),{target:{value:query}})
  fireEvent.click(button('精确搜索'))
  fireEvent.click(await screen.findByText('加载更多'))
  await screen.findByText('same · method · 13 · 精确')
  fireEvent.click(rowAction('same · method · 13 · 精确','查看调用'))
  await screen.findByText('继续追踪')
  back()
  const input=await screen.findByLabelText('检索内容')
  input.focus()
  fireEvent.change(input,{target:{value:'new lookup'}})
  await waitFor(()=>expect(settle).toBeTypeOf('function'))
  await act(async()=>settle())
  await screen.findByText('same · type · 13 · 精确')
  expect(document.activeElement).toBe(input)
  expect(requests.filter(f=>f.op==='search')).toHaveLength(3)
  expect(screen.queryByText('same · method · 13 · 精确')).toBeNull()
})
