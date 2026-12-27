import {act,cleanup,fireEvent,render,screen} from '@testing-library/react'
import {afterEach,expect,test,vi} from 'vitest'
import {DesktopApp} from '../../App'
import {navigate} from '../../navigation/routes'
import type {NativeBridge,NativeEvent} from '../../api/native'
import type {RepositoryBridge} from '../../api/repositoryManagement'
import {sourceReply,type SourceFrame} from '../../api/callSource'

const scope={workspace:'w',release:'a'}
const rule_version='triai/1'
const args=['257','258','18446744073709551617']
const summary={view:'summary',member:true,honey_id:'h',relation:'R18',args}
const binding={...scope,repository:'r',honey_id:summary.honey_id,args}
const data={...binding,offset:'9007199254740993',chunk:'Zg=='}
const frame:SourceFrame={op:'call_source',id:'source-1',args:binding}
const open=()=>screen.getByRole('button',{name:'查看原文'})
const region=()=>screen.findByRole('region',{name:'调用原文'})
const summaryOnly='仅限关系摘要'
afterEach(()=>{cleanup();vi.unstubAllGlobals();history.replaceState(null,'','/')})

function install(patch:Partial<RepositoryBridge>={},change:Partial<typeof summary>={}){
  const events=new Set<(event:NativeEvent)=>void>()
  const access=new Set<(event:'revoked')=>void>()
  const send=vi.fn<NativeBridge['send']>(async({id,op,args})=>{
    if(op==='context')return {id,result:{...args,targets:['7'],changes:[],snapshots:[],rule_version}}
    if(op==='explain')return {id,result:{...scope,release:args.release,rule_version,result:{...summary,...change}}}
    return {id,error:'BAD_QUERY'}
  })
  const reader={protocol:1,workspace:'w',generation:'g',send,cancel:vi.fn(),
    subscribe(fn:(event:NativeEvent)=>void){events.add(fn);return ()=>events.delete(fn)}}
  const source=vi.fn<NonNullable<RepositoryBridge['source']>>(async({id})=>({id,result:data}))
  const bridge:RepositoryBridge={protocol:1,workspace:'w',generation:'g',send:vi.fn(),repositories:['r'],source,
    subscribe(fn){access.add(fn);return ()=>access.delete(fn)},...patch}
  vi.stubGlobal('triAI',reader)
  vi.stubGlobal('triAIRepositories',bridge)
  navigate({page:'honey',context:scope,selection:'h'})
  render(<DesktopApp/>)
  return {reader,send,source,bridge,revoke:()=>act(()=>access.forEach(fn=>fn('revoked'))),
    disconnect:()=>act(()=>events.forEach(fn=>fn('disconnected')))}
}

test('an explicit source request is byte-bound, separate from summary reads, and Escape returns focus',async()=>{
  const {source,send,bridge,revoke}=install()
  const trigger=await screen.findByText('查看原文')
  expect(source).not.toHaveBeenCalled()
  trigger.focus()
  fireEvent.click(trigger)
  const text=await region()
  expect(text.textContent).toBe('f')
  expect(screen.getByText('仓库 · r').tagName).toBe('P')
  expect(screen.getByRole('list',{name:'调用来源'}).contains(text)).toBe(true)
  expect(screen.getByText('字节偏移 · 9007199254740993').tagName).toBe('P')
  expect(source.mock.calls[0][0]).toEqual({...frame,id:expect.stringMatching(/^source-[1-9][0-9]{0,120}$/)})
  expect(bridge.send).not.toHaveBeenCalled()
  expect(send.mock.calls.map(([request])=>request.op)).toEqual(['context','explain'])
  expect(screen.queryByRole('button',{name:'离线回放'})).toBeNull()
  expect(document.activeElement).toBe(text)
  fireEvent.keyDown(text,{key:'Escape',isComposing:true})
  expect(text.isConnected).toBe(true)
  fireEvent.keyDown(text,{key:'Escape'})
  expect(document.activeElement).toBe(open())
  expect(text.isConnected).toBe(false)
  fireEvent.click(open())
  const second=await region()
  expect(source.mock.calls[1][0].id).not.toBe(source.mock.calls[0][0].id)
  revoke()
  expect(second.isConnected).toBe(false)
  expect(screen.queryByText('查看原文')).toBeNull()
  expect(screen.getByText('关系成立')).toBeTruthy()
  expect(screen.getByRole('alert').textContent).toContain('原文授权已撤销')
})

test.each<[Partial<RepositoryBridge>,Partial<typeof summary>]>([
  [{source:undefined},{}],[{generation:'other'},{}],[{workspace:'other'},{}],
  [{repositories:['r','s']},{}],[{},{relation:'R11'}],[{},{member:false}],[{},{args:['1','2']}],
])('no automatic or manual source read outside a unique granted R18 summary %#',async(patch,change)=>{
  const {source}=install(patch,change)
  await screen.findByText(summaryOnly)
  expect(screen.queryByText('查看原文')).toBeNull()
  expect(source).not.toHaveBeenCalled()
})

test.each(['close','revoke','disconnect','reader-generation','release'])('late bytes suppressed after %s',async reason=>{
  let finish!:()=>void
  const {reader,revoke,disconnect}=install({source:({id})=>new Promise(resolve=>{
    finish=()=>resolve({id,result:data})
  })})
  fireEvent.click(await screen.findByText('查看原文'))
  await screen.findByText('正在读取原文…')
  if(reason==='close')fireEvent.click(screen.getByText('收起原文'))
  else if(reason==='revoke')revoke()
  else if(reason==='disconnect')disconnect()
  else if(reason==='reader-generation')reader.generation='replacement'
  else act(()=>navigate({page:'honey',context:{...scope,release:'new'},selection:'h'}))
  await act(async()=>finish())
  expect(screen.queryByRole('region',{name:'调用原文'})).toBeNull()
  expect(screen.queryByText('f')).toBeNull()
})

test('a rejected fragment is not exposed as text or an alternative replay action',async()=>{
  install({source:async({id})=>({id,result:{...data,repository:'wrong',chunk:btoa('private text')}})})
  fireEvent.click(await screen.findByText('查看原文'))
  expect((await screen.findByRole('alert')).textContent).toContain('调用原文读取失败')
  expect(document.body.textContent).not.toContain('private text')
  expect(document.querySelector('pre')).toBeNull()
  expect(screen.queryByText('离线回放')).toBeNull()
})

test('source response validates exact identity, canonical UTF-8 bytes and bounded offset arithmetic',()=>{
  const decode=(patch:object={})=>sourceReply(frame,{id:frame.id,result:{...data,...patch}})
  for(const patch of [{workspace:'wrong'},{repository:'s'},{release:'b'},{honey_id:'other'},
    {args:['257','258','1']},{args:['257','258']},{offset:0},{offset:'01'},
    {offset:'18446744073709551615'},{chunk:'Zg'},{chunk:'Zh=='},{chunk:'Zg==\n'},
    {chunk:''},{chunk:'/w=='},{chunk:btoa('x'.repeat(65537))},{replay:true}]){
    expect(()=>decode(patch)).toThrow('BAD_FRAME')
  }
  expect(()=>sourceReply(frame,{id:'source-2',result:data})).toThrow('BAD_FRAME')
  expect(()=>sourceReply(frame,{id:frame.id,result:data,error:'FORBIDDEN'})).toThrow('BAD_FRAME')
  expect(decode({chunk:btoa('x'.repeat(65536))}).text.length).toBe(65536)
  expect(decode({offset:'18446744073709551614'}).text).toBe('f')
})

test('retry only refreshes the same authenticated fragment and restores keyboard focus',async()=>{
  const {source,send}=install()
  source.mockImplementationOnce(async({id})=>({id,error:'BAD_SOURCE'}))
  const trigger=await screen.findByText('查看原文')
  trigger.focus()
  fireEvent.click(trigger)
  const retry=await screen.findByRole('button',{name:'重试'})
  const marker=()=>screen.queryByText(/字节偏移/)?.querySelector('.honey-locator')
  expect(marker()).toBeFalsy()
  expect(document.activeElement).toBe(retry)
  expect(screen.getByRole('alert').textContent).toBe('调用原文读取失败 · 归档异常')
  expect(retry.getAttribute('aria-describedby')).toBe(screen.getByRole('alert').id)
  fireEvent.click(retry)
  const text=await region()
  const first=marker()!
  expect(first.getAttribute('data-motion')).toBe('running')
  expect(document.activeElement).toBe(text)
  expect(screen.queryByRole('alert')).toBeNull()
  expect(screen.queryByText('重试')).toBeNull()
  expect(source.mock.calls.map(([request])=>request.args)).toEqual([binding,binding])
  expect(source.mock.calls[0][0].id).not.toBe(source.mock.calls[1][0].id)
  expect(send.mock.calls.map(([request])=>request.op)).toEqual(['context','explain'])
  fireEvent.keyDown(text,{key:'Escape'})
  expect(first.isConnected).toBe(false)
  expect(document.activeElement).toBe(open())
})

test.each(['escape','revoke','disconnect','release','reopen','move-focus'])('late retry respects %s',async reason=>{
  let finish!:()=>void
  const {source,revoke,disconnect}=install()
  source.mockImplementationOnce(async({id})=>({id,error:'BAD_SOURCE'}))
    .mockImplementationOnce(({id})=>new Promise(resolve=>{
      finish=()=>resolve({id,result:{...data,chunk:btoa('late excerpt')}})
    }))
  fireEvent.click(await screen.findByText('查看原文'))
  const retry=await screen.findByRole('button',{name:'重试'})
  retry.focus()
  fireEvent.click(retry)
  const toggle=screen.getByText('收起原文')
  expect(document.activeElement).toBe(toggle)
  expect(screen.queryByText('重试')).toBeNull()
  if(reason==='escape'||reason==='reopen'){
    fireEvent.keyDown(toggle,{key:'Escape'})
    expect(document.activeElement).toBe(open())
    if(reason==='reopen'){
      fireEvent.click(open())
      await region()
    }
  }else if(reason==='revoke')revoke()
  else if(reason==='disconnect')disconnect()
  else if(reason==='move-focus')screen.getByLabelText('后退').focus()
  else act(()=>navigate({page:'honey',context:{...scope,release:'other'},selection:'h'}))
  await act(async()=>finish())
  expect(source).toHaveBeenCalledTimes(reason==='reopen'?3:2)
  if(reason==='move-focus'){
    expect((await region()).textContent).toBe('late excerpt')
    expect(document.activeElement).toBe(screen.getByLabelText('后退'))
  }else{
    expect(screen.queryByText('late excerpt')).toBeNull()
    if(reason==='reopen')expect((await region()).textContent).toBe('f')
    else expect(screen.queryByRole('region',{name:'调用原文'})).toBeNull()
  }
})

test('a revoked source never offers retry and an existing error action is retired',async()=>{
  const {source,revoke}=install()
  source.mockImplementationOnce(async({id})=>({id,error:'BAD_SOURCE'}))
  fireEvent.click(await screen.findByText('查看原文'))
  const retry=await screen.findByRole('button',{name:'重试'})
  revoke()
  expect(retry.isConnected).toBe(false)
  expect(screen.queryByText('重试')).toBeNull()
  expect(screen.queryByText('查看原文')).toBeNull()
  expect(screen.getByRole('alert').textContent).toContain('授权已撤销')
  expect(source).toHaveBeenCalledOnce()
})
