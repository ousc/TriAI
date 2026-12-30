import { selectChoice } from '@/components/ui/selectChoice'
import {act,cleanup,fireEvent,render,screen,waitFor,within} from '@testing-library/react'
import {afterEach,expect,test,vi} from 'vitest'
import {createService,type Context,type Frame,type Outputs} from '../api/contracts'
import type {NativeEvent} from '../api/native'
import {parseRoute} from '../navigation/routes'
import {ServiceReader} from './ServiceReader'

afterEach(()=>{cleanup();vi.unstubAllGlobals();history.replaceState(null,'','/')})
const scope={workspace:'w',release:'a'}
const context:Context={...scope,targets:['7'],snapshots:['8'],changes:[],rule_version:'triai/1'}
type Item=Outputs['search']['items'][number]
function occurrence(entity:string,slot:string|null=null):Item{
  const path=slot?'api/lib.ets':'src/main.ets'
  const file=JSON.stringify([slot,Array.from(new TextEncoder().encode(path))])
  const blob=JSON.stringify([(slot?'a':'b').repeat(64)])
  const site=JSON.stringify(['1','16','23','decl','0'])
  return {entity,label:JSON.stringify([file,blob,site]),kind:'occurrence',source:'text',score:1}
}
const summary=(file:string,entity:string,honey_id:string)=>({
  ...scope,rule_version:'triai/1',result:{view:'summary',member:true,relation:'R04',args:[file,entity],honey_id},
})
const selection=(...rows:string[][])=>({...scope,result:{op:'select',rows,next_cursor:null}})
const id1='1'.repeat(64),id2='2'.repeat(64)
const button=(name:string)=>screen.getByRole('button',{name})
async function search(replies:unknown[],items=[occurrence('256'),occurrence('257','api')],mode='text'){
  const frames:Frame[]=[]
  const signals:(AbortSignal|undefined)[]=[]
  const service=createService({protocol:1,async send(frame,signal){
    frames.push(frame)
    signals.push(signal)
    const result=frame.op==='search'?
      {workspace:frame.args.workspace,release:frame.args.release,coverage:'complete',items,next_cursor:null}:
      await replies.shift()
    return {id:frame.id,result}
  }})
  const view=(release:string)=><ServiceReader context={{...context,release}} service={service}
    route={{page:'search',context:{...scope,release}}}/>
  const {rerender}=render(view('a'))
  selectChoice(screen.getByLabelText('检索方式'),mode)
  fireEvent.change(screen.getByLabelText('检索内容'),{target:{value:'resolve'}})
  fireEvent.submit(screen.getByRole('search',{name:'代码检索'}))
  const rows=within(await screen.findByRole('list',{name:'检索候选'})).getAllByRole('listitem')
  return {frames,signals,rows,switchRelease:()=>rerender(view('b'))}
}

test('position honey is requested per lexical row and opens the verified release-bound citation',async()=>{
  const {rows,frames}=await search([
    selection(['123','256']),summary('123','256',id1),
    selection(['124','257']),summary('124','257',id2),
  ])
  const trigger=(i:number)=>within(rows[i]).getByRole('button',{name:'位置蜜'})
  const first=trigger(0)
  act(()=>first.focus())
  fireEvent.pointerEnter(first,{pointerType:'mouse'})
  expect(frames.map(frame=>frame.op)).toEqual(['search'])
  expect(first.getAttribute('aria-describedby')).toBe(rows[0].querySelector('p')?.id)
  expect(first.querySelector('svg')).toBeTruthy()
  fireEvent.click(first)
  await within(rows[0]).findByText('R04 · 文件 123 · 位置 256')
  expect(within(rows[0]).getByText('蜜 '+id1)).toBeTruthy()
  expect(screen.queryByRole('button',{name:'查看原文'})).toBeNull()
  expect(first.getAttribute('aria-expanded')).toBe('true')
  expect(first.getAttribute('aria-controls')).toBe(screen.getByRole('region',{name:'位置蜜 · 256'}).id)
  expect(within(rows[1]).queryByRole('region')).toBeNull()
  expect(frames[1].args).toEqual({...scope,request:{op:'select',relation:'R04',args:[null,'256'],limit:2}})
  expect(frames[2].args).toEqual({...scope,subject:{relation:'R04',args:['123','256']},view:'summary'})
  fireEvent.click(button('收起位置蜜'))
  expect(document.activeElement).toBe(first)
  expect(screen.queryByText('蜜 '+id1)).toBeNull()
  fireEvent.click(trigger(1))
  await within(rows[1]).findByText('R04 · 文件 124 · 位置 257')
  const chip=button('查看蜜 '+id2)
  expect(chip.hasAttribute('data-citation-chip')).toBe(true)
  fireEvent.click(chip)
  expect(parseRoute(location.hash)).toEqual({page:'honey',context:scope,selection:id2})
  expect(frames.map(frame=>frame.op)).toEqual(['search','query','explain','query','explain'])
})

test('cancelling the pending summary aborts both steps and ignores late results after retry',async()=>{
  let finish!:(value:unknown)=>void
  const late=new Promise(resolve=>{finish=resolve})
  const {rows,frames,signals}=await search([selection(['123','256']),late,
    selection(['123','256']),summary('123','256',id2)])
  const trigger=within(rows[0]).getByRole('button',{name:'位置蜜'})
  fireEvent.click(trigger)
  await waitFor(()=>expect(frames).toHaveLength(3))
  expect(rows[0].querySelector('.reader-loader output')?.textContent).toBe('正在读取位置蜜…')
  fireEvent.click(button('取消读取'))
  expect(signals[1]).toBe(signals[2])
  expect(signals[2]?.aborted).toBe(true)
  expect(document.activeElement).toBe(trigger)
  fireEvent.click(trigger)
  await screen.findByText('蜜 '+id2)
  await act(async()=>finish(summary('123','256',id1)))
  expect(screen.queryByText('蜜 '+id1)).toBeNull()
  expect(button('查看蜜 '+id2)).toBeTruthy()
})

test('ambiguous membership or a mismatched summary never renders a citation and retry stays in its row',async()=>{
  const {rows}=await search([selection(['123','256'],['124','256']),
    selection(['123','256']),summary('123','257',id2),
    selection(['123','256']),summary('123','256',id1)])
  fireEvent.click(within(rows[0]).getByRole('button',{name:'位置蜜'}))
  for(let i=0;i<2;i++){
    await within(rows[0]).findByRole('alert')
    expect(screen.queryByRole('button',{name:/查看蜜/})).toBeNull()
    expect(within(rows[1]).queryByRole('alert')).toBeNull()
    fireEvent.click(button('重试'))
  }
  await screen.findByText('蜜 '+id1)
  expect(screen.queryByRole('alert')).toBeNull()
})

test('changing releases aborts the outstanding selection before any summary can be requested',async()=>{
  let finish!:(value:unknown)=>void
  const {rows,signals,frames,switchRelease}=await search([new Promise(resolve=>{finish=resolve})])
  fireEvent.click(within(rows[0]).getByRole('button',{name:'位置蜜'}))
  switchRelease()
  expect(signals[1]?.aborted).toBe(true)
  await act(async()=>finish(selection(['123','256'])))
  expect(frames.some(frame=>frame.op==='explain')).toBe(false)
  expect(screen.queryByRole('region',{name:'位置蜜 · 256'})).toBeNull()
})

test.each(['exact','text','hybrid'])('only validated lexical occurrence labels expose position honey in %s mode',async mode=>{
  const item=occurrence('301')
  const {frames}=await search([],mode==='text'?[
    {...item,label:'not an identity'},
    {...item,entity:'302',source:'exact'},
    {...item,entity:'303',kind:'symbol'},
  ]:[item],mode)
  expect(screen.queryByRole('button',{name:'位置蜜'})).toBeNull()
  expect(frames).toHaveLength(1)
})

const subject={...scope,file:'123',entity:'256',honey_id:id1}
function excerpt(text='resolve',offset='16'){
  return {...subject,offset,chunk:btoa(String.fromCharCode(...new TextEncoder().encode(text)))}
}
async function granted(...followingReplies:unknown[]){
  const listeners=new Set<(event:NativeEvent)=>void>()
  const resets=new Set<()=>void>()
  const positionSource=vi.fn<(request:typeof subject)=>Promise<unknown>>()
  vi.stubGlobal('triAI',Object.freeze({
    generation:'g1',workspace:scope.workspace,protocol:1,send:vi.fn(),cancel:vi.fn(),positionSource,
    subscribe(fn:(event:NativeEvent)=>void){
      listeners.add(fn)
      return ()=>{listeners.delete(fn)}
    },
    subscribePositionReset(fn:()=>void){
      resets.add(fn)
      return ()=>{resets.delete(fn)}
    },
  }))
  const result=await search([selection(['123','256']),summary('123','256',id1),...followingReplies])
  expect(screen.queryByText('查看原文')).toBeNull()
  fireEvent.click(within(result.rows[0]).getByRole('button',{name:'位置蜜'}))
  const control=await screen.findByRole('button',{name:'查看原文'})
  const reset=()=>act(()=>{for(const fn of [...resets])fn()})
  return {...result,control,positionSource,reset,resets,retire:()=>act(()=>{
    for(const fn of [...listeners])fn('revoked')
  })}
}

test('a position reset removes displayed bytes, keeps the summary and waits for explicit reread',async()=>{
  const {control,positionSource,reset,resets,frames}=await granted()
  positionSource.mockResolvedValueOnce(excerpt('private')).mockResolvedValueOnce(excerpt('resolve'))
  fireEvent.click(control)
  const previous=await screen.findByRole('region',{name:'位置原文 · 256'})
  expect(previous.textContent).toBe('private')
  reset()
  expect(previous.isConnected).toBe(false)
  expect(screen.queryByText('private')).toBeNull()
  expect(screen.getByText('蜜 '+id1)).toBeTruthy()
  expect(control.getAttribute('aria-expanded')).toBe('false')
  expect(positionSource).toHaveBeenCalledOnce()
  fireEvent.click(button('查看原文'))
  await screen.findByText('resolve')
  expect(positionSource.mock.calls).toEqual([[subject],[subject]])
  expect(frames.map(frame=>frame.op)).toEqual(['search','query','explain'])
  fireEvent.click(button('收起位置蜜'))
  expect(resets.size).toBe(0)
})

test('a position reset aborts a pending read, and its late reply cannot replace a manual retry',async()=>{
  const {control,positionSource,reset}=await granted()
  let finish!:(reply:unknown)=>void
  positionSource.mockImplementationOnce(()=>new Promise<unknown>(resolve=>{finish=resolve}))
    .mockResolvedValueOnce(excerpt('resolve'))
  fireEvent.click(control)
  await waitFor(()=>expect(positionSource).toHaveBeenCalledOnce())
  reset()
  expect(screen.queryByText('正在读取原文…')).toBeNull()
  expect(positionSource).toHaveBeenCalledOnce()
  fireEvent.click(button('查看原文'))
  await screen.findByText('resolve')
  await act(async()=>finish(excerpt('private')))
  expect(screen.queryByText('private')).toBeNull()
  expect(screen.getByRole('region',{name:'位置原文 · 256'}).textContent).toBe('resolve')
  expect(positionSource).toHaveBeenCalledTimes(2)
})

test.each(['denied','revoked'])('a position reset never re-enables a %s source action',async reason=>{
  const {control,positionSource,retire,reset}=await granted()
  if(reason==='denied'){
    positionSource.mockRejectedValueOnce(new Error('FORBIDDEN'))
    fireEvent.click(control)
    await screen.findByText('原文不可用')
  }else retire()
  reset()
  expect(screen.queryByRole('button',{name:'查看原文'})).toBeNull()
  expect(screen.queryByRole('button',{name:'重试'})).toBeNull()
  expect(screen.getByText('蜜 '+id1)).toBeTruthy()
  expect(positionSource).toHaveBeenCalledTimes(reason==='denied'?1:0)
})

test('only the explicit source action sends the verified five fields and collapse removes the exact text',async()=>{
  const {control,positionSource,frames,rows}=await granted()
  positionSource.mockResolvedValue(excerpt())
  act(()=>control.focus())
  fireEvent.pointerEnter(control,{pointerType:'mouse'})
  expect(positionSource).not.toHaveBeenCalled()
  fireEvent.click(control)
  const region=await within(rows[0]).findByRole('region',{name:'位置原文 · 256'})
  expect(region.querySelector('code')?.textContent).toBe('resolve')
  expect(control.getAttribute('aria-controls')).toBe(region.id)
  expect(positionSource.mock.calls).toEqual([[subject]])
  expect(frames.map(frame=>frame.op)).toEqual(['search','query','explain'])
  fireEvent.click(button('收起原文'))
  expect(document.activeElement).toBe(control)
  expect(region.isConnected).toBe(false)
  expect(screen.getByText('蜜 '+id1)).toBeTruthy()
  fireEvent.click(button('查看原文'))
  await screen.findByRole('region',{name:'位置原文 · 256'})
  fireEvent.click(button('收起位置蜜'))
  expect(screen.queryByText('resolve')).toBeNull()
})

test('offset and UTF-8 byte length must match the syntax hit before any text is displayed',async()=>{
  const {control,positionSource}=await granted()
  positionSource.mockResolvedValueOnce(excerpt('private','17'))
    .mockResolvedValueOnce(excerpt('机密12345'))
    .mockResolvedValueOnce(excerpt('甲乙Z'))
  fireEvent.click(control)
  for(let i=0;i<2;i++){
    await screen.findByText('原文不可用')
    expect(screen.queryByText(/private|机密/)).toBeNull()
    expect(screen.queryByRole('region',{name:'位置原文 · 256'})).toBeNull()
    fireEvent.click(button('重试'))
  }
  const region=await screen.findByRole('region',{name:'位置原文 · 256'})
  expect(region.querySelector('code')?.textContent).toBe('甲乙Z')
  expect(positionSource).toHaveBeenCalledTimes(3)
})

test('cancelling a source read never cancels the summary or exposes a late source response',async()=>{
  const {control,positionSource}=await granted()
  let finish!:(reply:unknown)=>void
  positionSource.mockImplementationOnce(()=>new Promise<unknown>(resolve=>{finish=resolve}))
  fireEvent.click(control)
  await waitFor(()=>expect(positionSource).toHaveBeenCalledOnce())
  expect(screen.getByText('正在读取原文…')).toBeTruthy()
  fireEvent.click(button('取消读取'))
  await act(async()=>finish(excerpt('private')))
  expect(screen.queryByText('private')).toBeNull()
  expect(button('查看原文')).toBe(control)
  expect(screen.getByText('蜜 '+id1)).toBeTruthy()
})

test.each(['revoked','release'])('%s removes a displayed excerpt and the old grant control',async cause=>{
  const {control,positionSource,retire,switchRelease}=await granted()
  positionSource.mockResolvedValueOnce(excerpt('private'))
  fireEvent.click(control)
  await screen.findByText('private')
  if(cause==='revoked')retire()
  else{
    switchRelease()
    await screen.findByRole('list',{name:'检索候选'})
  }
  expect(screen.queryByText('private')).toBeNull()
  expect(screen.queryByText('查看原文')).toBeNull()
  expect(screen.queryByText('收起原文')).toBeNull()
})

test.each(['absent','denied','stale-receipt'] as const)(
  'the same occurrence after a live release switch cannot inherit source access (%s)',async access=>{
    // Intentionally reuse every visible label, file ID, entity and byte range.
    // In the stale-receipt case even the honey handle matches; only release differs.
    const honey=access==='stale-receipt'?id1:id2
    const {control,rows,frames,positionSource,switchRelease}=await granted(
      {...selection(['123','256']),release:'b'},
      {...summary('123','256',honey),release:'b'},
    )
    const label='主仓库 · src/main.ets · 16–23 · 声明 · 256 · 词法'
    expect(within(rows[0]).getByText(label)).toBeTruthy()
    positionSource.mockResolvedValueOnce(excerpt('private'))
    fireEvent.click(control)
    const old=await screen.findByRole('region',{name:'位置原文 · 256'})
    expect(old.querySelector('code')?.textContent).toBe('private')
    expect(positionSource.mock.calls).toEqual([[subject]])

    if(access==='absent'){
      vi.stubGlobal('triAI',Object.freeze({
        generation:'g2',workspace:scope.workspace,protocol:1,send:vi.fn(),cancel:vi.fn(),
        subscribe:()=>()=>{},
      }))
    }else if(access==='denied')positionSource.mockRejectedValueOnce(new Error('FORBIDDEN'))
    else positionSource.mockResolvedValueOnce(excerpt('private'))

    switchRelease()
    expect(old.isConnected).toBe(false)
    expect(control.isConnected).toBe(false)
    expect(screen.queryByText('private')).toBeNull()
    expect(screen.queryByText('蜜 '+id1)).toBeNull()
    const hit=await screen.findByText(label)
    const row=within(hit.closest('li')!)
    const trigger=row.getByRole('button',{name:'位置蜜'})
    expect(trigger.getAttribute('aria-expanded')).toBe('false')
    fireEvent.click(trigger)
    await row.findByText('蜜 '+honey)
    expect(frames.slice(3).map(frame=>[frame.op,frame.args.release])).toEqual([
      ['search','b'],['query','b'],['explain','b'],
    ])
    expect(positionSource).toHaveBeenCalledOnce()
    if(access==='absent'){
      expect(row.queryByRole('button',{name:'查看原文'})).toBeNull()
    }else{
      fireEvent.click(row.getByRole('button',{name:'查看原文'}))
      await row.findByText('原文不可用')
      expect(positionSource.mock.calls).toEqual([[subject],[{...subject,release:'b',honey_id:honey}]])
    }
    expect(screen.queryByRole('region',{name:'位置原文 · 256'})).toBeNull()
    expect(screen.queryByText('private')).toBeNull()
  },
)

test('an unapproved position cannot be retried or used to reveal another row',async()=>{
  const {control,positionSource}=await granted()
  positionSource.mockRejectedValueOnce(new Error('FORBIDDEN'))
  fireEvent.click(control)
  await screen.findByText('原文不可用')
  expect(screen.queryByRole('button',{name:'重试'})).toBeNull()
  expect(screen.queryByRole('button',{name:'查看原文'})).toBeNull()
  expect(screen.getByText('蜜 '+id1)).toBeTruthy()
})

test('revocation discards the pending bytes even if the private bridge still replies',async()=>{
  const {control,positionSource,retire}=await granted()
  let finish!:(reply:unknown)=>void
  positionSource.mockImplementationOnce(()=>new Promise<unknown>(resolve=>{finish=resolve}))
  fireEvent.click(control)
  await waitFor(()=>expect(positionSource).toHaveBeenCalledOnce())
  retire()
  await act(async()=>finish(excerpt('private')))
  expect(screen.queryByText(/private|查看原文|收起原文|正在读取原文/)).toBeNull()
})
