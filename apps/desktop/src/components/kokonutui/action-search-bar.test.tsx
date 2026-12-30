import {Button as ControlButton} from '@/components/ui/Button'
import {act,cleanup,fireEvent,render,screen,waitFor,within} from '@testing-library/react'
import {afterEach,expect,test,vi} from 'vitest'
import {App} from '../../App'
import {nativeSession,type NativeBridge,type NativeEvent} from '../../api/native'
import type {RepositoryBridge} from '../../api/repositoryManagement'
import {navigate,parseRoute} from '../../navigation/routes'
import ActionSearchBar from './action-search-bar'

const scope={workspace:'atlas',release:'r1'}
const context={...scope,rule_version:'triai/1',targets:['7'],snapshots:[],changes:[]}
const button=()=>screen.getByRole('button',{name:'命令面板'})
const input=()=>screen.getByRole('combobox',{name:'查找命令与符号'})
afterEach(()=>{cleanup();vi.unstubAllGlobals();history.replaceState(null,'','/')})

function mount(send:NativeBridge['send']) {
  const cancel=vi.fn(async()=>{})
  let notify!:(event:NativeEvent)=>void
  const native=nativeSession({protocol:1,workspace:scope.workspace,generation:'g',cancel,
    send:frame=>frame.op==='context'?Promise.resolve({id:frame.id,result:context}):send(frame),
    subscribe(fn){notify=fn;return ()=>{}}})
  navigate({page:'overview',context:scope})
  render(<App native={native}/>)
  return {cancel,emit:(event:NativeEvent)=>act(()=>notify(event))}
}

test('the palette has only granted routes, returns focus and respects composition',()=>{
  render(<><ControlButton>上一个</ControlButton><ActionSearchBar available={['overview','repositories']}
    current={{page:'overview'}} workspace="atlas"/></>)
  const previous=screen.getByText('上一个')
  previous.focus()
  fireEvent.keyDown(previous,{key:'k',ctrlKey:true,isComposing:true})
  expect(screen.queryByRole('dialog')).toBeNull()
  fireEvent.keyDown(previous,{key:'k',ctrlKey:true})
  expect(document.activeElement).toBe(input())
  expect(screen.getAllByRole('option')).toHaveLength(2)
  fireEvent.keyDown(input(),{key:'ArrowDown'})
  expect(screen.getByRole('option',{selected:true}).textContent).toContain('仓库')
  fireEvent.keyDown(input(),{key:'Enter',isComposing:true})
  expect(location.hash).toBe('')
  fireEvent.compositionStart(input())
  fireEvent.keyDown(input(),{key:'Escape',isComposing:true})
  expect(screen.getByRole('dialog',{name:'命令面板'}).contains(input())).toBe(true)
  fireEvent.compositionEnd(input())
  fireEvent.keyDown(input(),{key:'Escape'})
  expect(document.activeElement).toBe(previous)
  fireEvent.click(button())
  fireEvent.click(screen.getByRole('button',{name:'关闭命令面板'}))
  expect(document.activeElement).toBe(button())
  fireEvent.click(button())
  fireEvent.change(input(),{target:{value:'仓库'}})
  fireEvent.click(screen.getByRole('option'))
  expect(parseRoute(location.hash)).toEqual({page:'repositories'})
})

test('a pinned native search opens calls by entity, without writing the query into history',async()=>{
  const send=vi.fn<NativeBridge['send']>(async frame=>({id:frame.id,result:{
    ...scope,coverage:'complete',next_cursor:null,items:frame.op==='search'?
      [{entity:'91',kind:'occurrence',label:'resolve',source:'text',score:1}]:[],
  }}))
  mount(send)
  await screen.findByRole('button',{name:'命令面板'})
  const start=screen.getByRole('button',{name:'后退'})
  start.focus()
  fireEvent.keyDown(start,{key:'k',metaKey:true})
  const field=await screen.findByRole('combobox',{name:'查找命令与符号'})
  expect(document.activeElement).toBe(field)
  fireEvent.change(input(),{target:{value:'private query'}})
  const hit=await screen.findByRole('option',{name:/resolve/})
  expect(send.mock.calls[0][0].args).toEqual({...scope,text:'private query',mode:'text',limit:8})
  expect(input().getAttribute('aria-activedescendant')).toBe(hit.id)
  fireEvent.keyDown(input(),{key:'Enter'})
  expect(parseRoute(location.hash)).toEqual({context:scope,page:'calls',selection:'91'})
  expect(location.hash).not.toContain('private')
  expect(screen.queryByRole('dialog')).toBeNull()
  expect(document.activeElement).toBe(within(screen.getByRole('navigation')).getByRole('button',{name:'搜索'}))
  await waitFor(()=>expect(send.mock.calls.at(-1)?.[0].op).toBe('calls'))
})

test('closing cancels the query, disconnect and revocation remove the palette',async()=>{
  const send=vi.fn<NativeBridge['send']>(()=>new Promise(()=>{}))
  const {cancel,emit}=mount(send)
  fireEvent.click(await screen.findByRole('button',{name:'命令面板'}))
  fireEvent.change(input(),{target:{value:'private'}})
  await waitFor(()=>expect(send).toHaveBeenCalledOnce())
  fireEvent.keyDown(input(),{key:'Escape'})
  await waitFor(()=>expect(cancel).toHaveBeenCalledWith(send.mock.calls[0][0].id))
  fireEvent.click(button())
  expect(input().getAttribute('value')).toBe('')
  emit('disconnected')
  expect(screen.queryByRole('dialog')).toBeNull()
  emit('connected')
  fireEvent.click(await screen.findByRole('button',{name:'命令面板'}))
  emit('revoked')
  expect(screen.queryByRole('dialog')).toBeNull()
  expect(screen.queryByRole('button')).toBeNull()
})

test('the private repository name disappears independently from the public reader',async()=>{
  let revoke!:(event:'revoked')=>void
  const management:RepositoryBridge={
    protocol:1,generation:'g',workspace:scope.workspace,repositories:['root-api'],
    send:vi.fn(async()=>{}),subscribe(fn){revoke=fn;return ()=>{}},
  }
  vi.stubGlobal('triAIRepositories',management)
  const send=vi.fn<NativeBridge['send']>(async()=>{})
  mount(send)
  fireEvent.click(await screen.findByRole('button',{name:'命令面板'}))
  expect(screen.getByRole('option',{name:/root-api/})).toBeTruthy()
  act(()=>revoke('revoked'))
  expect(screen.queryByRole('dialog')).toBeNull()
  fireEvent.click(button())
  expect(screen.queryByText('root-api')).toBeNull()
  expect(screen.getByRole('option',{name:/atlas/})).toBeTruthy()
  expect(send).not.toHaveBeenCalled()
  expect(management.send).not.toHaveBeenCalled()
})

test('search denial offers no fallback or retry',async()=>{
  const send=vi.fn<NativeBridge['send']>(async({id})=>({id,error:'FORBIDDEN'}))
  mount(send)
  fireEvent.click(await screen.findByRole('button',{name:'命令面板'}))
  fireEvent.change(input(),{target:{value:'private-query'}})
  const dialog=within(screen.getByRole('dialog'))
  expect((await dialog.findByRole('alert')).textContent).toContain('授权')
  expect(dialog.queryByRole('option')).toBeNull()
  expect(dialog.queryByText('重试')).toBeNull()
  expect(send).toHaveBeenCalledOnce()
})

test('a workspace change clears results even when the new release has the same name',async()=>{
  function session(workspace:string) {
    return nativeSession({workspace,protocol:1,generation:'g',cancel:async()=>{},subscribe:()=>()=>{},
      send:async({op,id})=>({id,result:op==='context'?{...context,workspace}:{
        ...scope,workspace,coverage:'complete',next_cursor:null,items:[
          {entity:'81',kind:'symbol',label:workspace+'-private',score:1,source:'text'},
        ],
      }}),
    })
  }
  navigate({page:'overview',context:scope})
  const view=render(<App native={session('atlas')}/>)
  fireEvent.click(await screen.findByRole('button',{name:'命令面板'}))
  fireEvent.change(input(),{target:{value:'private'}})
  await screen.findByText('atlas-private')
  act(()=>navigate({page:'overview',context:{...scope,workspace:'other'}}))
  view.rerender(<App native={session('other')}/>)
  expect(screen.queryByRole('dialog')).toBeNull()
  fireEvent.click(await screen.findByRole('button',{name:'命令面板'}))
  expect(screen.queryByText('atlas-private')).toBeNull()
  expect(screen.getByText('other')).toBeTruthy()
  expect(input().getAttribute('value')).toBe('')
})
