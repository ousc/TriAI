import { selectChoice } from '@/components/ui/selectChoice'
import {act,cleanup,fireEvent,render,screen,waitFor,within} from '@testing-library/react'
import {afterEach,expect,test,vi} from 'vitest'
import {DesktopApp} from '../App'
import {navigate,parseRoute} from '../navigation/routes'
import {nativeSession,type NativeBridge,type NativeEvent} from './native'
import type {RepositoryBridge} from './repositoryManagement'
import type {SyncStatus} from '../pages/repositories/sync'

const scope={workspace:'w',release:'old'}
const context={...scope,targets:[],snapshots:[],changes:[],rule_version:'triai/1'}
function state(repository:string,revision='5'):SyncStatus {
  return {workspace:'w',repository,revision,enabled:true,paused:false,interval_seconds:50,
    running:false,manual_pending:false,last_success:null,next_sync:null,failure:null,default_tracking:null,branches:[]}
}
function setup(unpublished=false) {
  const readEvents=new Set<(event:NativeEvent)=>void>()
  const managementEvents=new Set<(event:'revoked')=>void>()
  const read=vi.fn<NativeBridge['send']>(async ({id,op})=>{
    if(op==='context') return unpublished?{id,error:'NO_RELEASE'}:{id,result:context}
    if(op==='query') return {id,result:{...scope,result:{op:'select',rows:[['1','333','555']],next_cursor:null}}}
    return {id,error:'BAD_QUERY'}
  })
  const reader:NativeBridge={protocol:1,workspace:'w',generation:'g',send:read,cancel:vi.fn(async()=>{}),
    subscribe(fn){readEvents.add(fn);return ()=>readEvents.delete(fn)}}
  const send=vi.fn<RepositoryBridge['send']>(async ({id,args})=>({id,result:state(args.repository)}))
  const bridge:RepositoryBridge={protocol:1,workspace:'w',generation:'g',repositories:['alpha','beta'],send,
    subscribe(fn){managementEvents.add(fn);return ()=>managementEvents.delete(fn)}}
  vi.stubGlobal('triAI',reader)
  vi.stubGlobal('triAIRepositories',bridge)
  navigate({page:'repositories',context:unpublished?undefined:scope})
  return {reader,bridge,send,read,readEvents,managementEvents}
}

afterEach(()=>{cleanup();vi.unstubAllGlobals();history.replaceState(null,'','/')})

test.each([undefined,{workspace:'other'},{generation:'old-grant'},{protocol:2},
  {repositories:['alpha','alpha']},{repositories:['../home']}])('missing or invalid management grant keeps read access %j',async patch=>{
  const {send,bridge}=setup()
  vi.stubGlobal('triAIRepositories',patch?{...bridge,...patch}:undefined)
  render(<DesktopApp/>)
  await screen.findByText('555')
  expect(screen.queryByLabelText('管理仓库')).toBeNull()
  expect(screen.queryByText('应用周期')).toBeNull()
  expect(send).not.toHaveBeenCalled()
})

test('management before the first release uses its own capability and exact authorized revision',async()=>{
  const {send,read}=setup(true)
  render(<DesktopApp/>)
  await screen.findByText('尚未发布首个版本')
  fireEvent.change(await screen.findByLabelText('周期（秒）'),{target:{value:'180'}})
  send.mockImplementationOnce(async({id})=>({id,result:{...state('alpha','6'),interval_seconds:180}}))
  fireEvent.click(screen.getByText('应用周期'))
  await screen.findByText(/已启用 · 180 秒/)
  expect(send.mock.calls.map(([f])=>f.args)).toEqual([
    {workspace:'w',repository:'alpha',action:'status'},
    {workspace:'w',repository:'alpha',revision:'5',action:'configure',enabled:true,paused:false,interval_seconds:180},
  ])
  for(const [frame] of send.mock.calls) {
    expect(frame.op).toBe('repository_sync')
    expect(frame.id).toMatch(/^sync-[1-9][0-9]{0,122}$/)
  }
  expect(read.mock.calls.map(([f])=>f.op)).toEqual(['context'])
  expect(parseRoute(location.hash)?.context).toBeUndefined()
})

async function openVersions() {
  const trigger=await screen.findByRole('button',{name:'版本与依赖'})
  expect(trigger.getAttribute('aria-expanded')).toBe('false')
  expect(screen.queryByText('555')).toBeNull()
  fireEvent.click(trigger)
  await screen.findByText('555')
  expect(trigger.getAttribute('aria-expanded')).toBe('true')
}

test('switching repository drops the old result, ignores ungranted selection and retires management independently',async()=>{
  const {send,managementEvents,reader,read}=setup()
  navigate({page:'repositories',context:scope,selection:'333'})
  let finish!:()=>void
  send.mockImplementationOnce(({id})=>new Promise(resolve=>{finish=()=>resolve({id,result:{...state('alpha'),interval_seconds:123}})}))
  render(<DesktopApp/>)
  await waitFor(()=>expect(send).toHaveBeenCalledOnce())
  expect(send.mock.calls[0][0].args.repository).toBe('alpha')
  expect(read.mock.calls.map(([f])=>f.op)).toEqual(['context'])
  await openVersions()
  selectChoice(screen.getByLabelText('管理仓库'),'beta')
  await screen.findByText(/已启用 · 50 秒/)
  await act(async()=>finish())
  expect(send.mock.calls.map(([frame])=>frame.args.repository)).toEqual(['alpha','beta'])
  expect(screen.queryByText(/123 秒/)).toBeNull()
  expect(reader.cancel).not.toHaveBeenCalled()
  act(()=>managementEvents.forEach(fn=>fn('revoked')))
  expect(screen.queryByLabelText('管理仓库')).toBeNull()
  // Losing the management grant remounts the read-only projection outside
  // the disclosure. It can still read the same pinned release.
  await screen.findByText('555')
  expect(screen.queryByRole('button',{name:'版本与依赖'})).toBeNull()
  expect(read.mock.calls.map(([frame])=>frame.op)).toEqual(['context','query','query'])
  expect(managementEvents.size).toBe(0)
  fireEvent.click(screen.getByRole('button',{name:'概览'}))
  await screen.findByText('搜索代码')
  expect(parseRoute(location.hash)).toEqual({page:'overview',context:scope})
  expect(read.mock.calls.map(([frame])=>frame.op)).toEqual(['context','query','query'])
})

test('an old status cannot authorize a write after rollback or reconnect and only declared requests cross the boundary',async()=>{
  const {reader,readEvents,send}=setup()
  const session=nativeSession(reader)
  const host=session.management!
  const signal=new AbortController().signal
  const status={workspace:'w',repository:'alpha',action:'status'} as const
  const mutation={...status,action:'sync',revision:'5'} as const
  await expect(host.request({...status,repository:'333'},signal)).rejects.toThrow('FORBIDDEN')
  await expect(host.request({...status,workspace:'foreign'},signal)).rejects.toThrow('FORBIDDEN')
  await expect(host.request(mutation,signal)).rejects.toThrow('STALE_PARENT')
  expect(send).not.toHaveBeenCalled()
  await host.request(status,signal)
  const injected={...mutation,path:'/tmp'}
  await expect(host.request(injected,signal)).rejects.toThrow('BAD_QUERY')
  await host.request(status,signal)
  readEvents.forEach(fn=>fn('disconnected'))
  readEvents.forEach(fn=>fn('connected'))
  await expect(host.request(mutation,signal)).rejects.toThrow('STALE_PARENT')
  send.mockImplementationOnce(async({id})=>({id,result:state('alpha','3')}))
  await expect(host.request(status,signal)).rejects.toThrow('STALE_PARENT')
  await expect(host.request(mutation,signal)).rejects.toThrow('STALE_PARENT')
  send.mockImplementationOnce(async({id})=>({id,result:state('beta')}))
  await expect(host.request(status,signal)).rejects.toThrow('BAD_FRAME')
  expect(send).toHaveBeenCalledTimes(4)
  session.close()
})

test('revoking read access interrupts an outstanding management call and rejects further requests',async()=>{
  const {reader,readEvents,send,managementEvents}=setup()
  const session=nativeSession(reader)
  const host=session.management!
  const signal=new AbortController().signal
  const status={workspace:'w',repository:'alpha',action:'status'} as const
  send.mockImplementationOnce(()=>new Promise(()=>{}))
  const pending=host.request(status,signal)
  readEvents.forEach(fn=>fn('revoked'))
  await expect(pending).rejects.toThrow('FORBIDDEN')
  await expect(host.request(status,signal)).rejects.toThrow('FORBIDDEN')
  expect(managementEvents.size).toBe(0)
  expect(send).toHaveBeenCalledOnce()
  session.close()
})

test.each([true,false])('authorized window identifies tracked refs, changes period and pauses/resumes without switching release (unpublished=%s)',async unpublished=>{
  const {send,bridge,read,managementEvents}=setup(unpublished)
  vi.stubGlobal('triAIRepositories',Object.freeze({...bridge,repositories:Object.freeze(['alpha'])}))
  const branch={
    tracking:'primary',selection:{branch:'feature/open'},profile:'debug',dependencies:'lock',
    generation:'1',remote_commit:'b'.repeat(40),published_commit:null,release:null,
    missing:false,last_success:null,failure:null,
  }
  const start:SyncStatus={...state('alpha'),enabled:false,default_tracking:'primary',
    branches:[branch,{...branch,tracking:'fixed',selection:{commit:'c'.repeat(40)}}]}
  let latest=start
  let confirm!:()=>void
  send.mockImplementation(async({id,args})=>{
    if(args.action==='status')return {id,result:latest}
    if(args.action!=='configure'||args.revision!==latest.revision)return {id,error:'STALE_PARENT'}
    if(args.paused)await new Promise<void>(done=>{confirm=done})
    latest={...latest,revision:String(Number(latest.revision)+1),enabled:args.enabled,
      paused:args.paused,interval_seconds:args.interval_seconds}
    return {id,result:latest}
  })
  render(<DesktopApp/>)
  const control=(name:string)=>screen.getByRole('button',{name})
  const policy=(name:string)=>screen.findByRole('group',{name:'定时同步 · '+name})
  const panel=await screen.findByRole('region',{name:'当前仓库 · alpha'})
  expect(within(panel).getByRole('heading',{name:'alpha'})).toBeTruthy()
  expect(within(panel).queryByRole('combobox',{name:'管理仓库'})).toBeNull()
  expect(within(panel).queryByLabelText('搜索仓库')).toBeNull()
  await policy('已关闭 · 50 秒')
  expect(screen.getByRole('treeitem',{name:'分支 · feature/open · primary · 默认'})).toBeTruthy()
  expect(screen.getByRole('treeitem',{name:'固定提交 · '+'c'.repeat(40)+' · fixed'})).toBeTruthy()
  fireEvent.click(control('启用定时同步'))
  await policy('已启用 · 50 秒')
  const input=screen.getByRole('textbox',{name:'周期（秒）'})
  fireEvent.change(input,{target:{value:'0'}})
  expect(input.getAttribute('aria-invalid')).toBe('true')
  expect(document.getElementById(input.getAttribute('aria-describedby')!)?.textContent).toContain('31536000')
  expect((control('应用周期') as HTMLButtonElement).disabled).toBe(true)
  fireEvent.change(input,{target:{value:'120'}})
  fireEvent.click(control('应用周期'))
  await policy('已启用 · 120 秒')
  const pause=control('暂停定时同步')
  pause.focus()
  fireEvent.click(pause)
  await waitFor(()=>expect(confirm).toBeTypeOf('function'))
  expect(screen.queryByRole('group',{name:/定时同步 · 已暂停/})).toBeNull()
  expect(pause.closest('fieldset[disabled]')).toBeTruthy()
  await act(async()=>confirm())
  await policy('已暂停 · 120 秒')
  const resume=control('恢复定时同步')
  expect(document.activeElement).toBe(resume)
  expect((control('立即同步') as HTMLButtonElement).disabled).toBe(true)
  fireEvent.click(resume)
  await policy('已启用 · 120 秒')
  expect(document.activeElement).toBe(control('暂停定时同步'))
  expect(send.mock.calls.slice(1).map(([frame])=>frame.args)).toEqual(
    [['5',false,50],['6',false,120],['7',true,120],['8',false,120]].map(([revision,paused,interval_seconds])=>
      ({workspace:'w',repository:'alpha',action:'configure',enabled:true,revision,paused,interval_seconds})))
  expect(read.mock.calls.map(([f])=>f.op)).toEqual(['context'])
  if(!unpublished){
    await openVersions()
    expect(read.mock.calls.map(([f])=>f.op)).toEqual(['context','query'])
  }else expect(screen.queryByRole('button',{name:'版本与依赖'})).toBeNull()
  expect(parseRoute(location.hash)?.context).toEqual(unpublished?undefined:scope)
  act(()=>managementEvents.forEach(notify=>notify('revoked')))
  expect(panel.isConnected).toBe(false)
  expect(screen.queryByRole('treeitem')).toBeNull()
  expect(screen.queryByRole('button',{name:'暂停定时同步'})).toBeNull()
},10000)

test('DesktopApp tracks and selects a default branch then confirms removal against the intended repository',async()=>{
  const {send,read}=setup()
  navigate({page:'overview',context:scope})
  const branch={tracking:'docs',selection:{branch:'feature/doc'},profile:'release',dependencies:'frozen'}
  const original={...branch,tracking:'stable',selection:{branch:'main'},generation:'1',remote_commit:null,
    published_commit:null,release:null,last_success:null,failure:null,missing:false}
  const start:SyncStatus={...state('beta'),default_tracking:'stable',branches:[original]}
  const saved:SyncStatus={...start,revision:'6',branches:[original,{...original,...branch}]}
  send.mockImplementationOnce(async({id})=>({id,result:start}))
    .mockImplementationOnce(async({id})=>({id,result:saved}))
    .mockImplementationOnce(async({id})=>({id,result:{...saved,revision:'7',default_tracking:'docs'}}))
    .mockImplementationOnce(async({id})=>({id,result:{...start,revision:'8',default_tracking:null}}))
  render(<DesktopApp/>)
  fireEvent.click(await screen.findByRole('button',{name:'beta'}))
  expect(parseRoute(location.hash)).toEqual({page:'repositories',context:scope,selection:'beta'})
  const panel=await screen.findByRole('region',{name:'当前仓库 · beta'})
  fireEvent.click(await within(panel).findByRole('button',{name:'添加跟踪'}))
  for(const [name,value] of [['跟踪标识','docs'],['分支短名','feature/doc'],['构建配置标识','release'],['依赖快照标识','frozen']]){
    fireEvent.change(screen.getByRole('textbox',{name}),{target:{value}})
  }
  fireEvent.click(screen.getByRole('button',{name:'确认添加跟踪'}))
  await screen.findByRole('treeitem',{name:'分支 · feature/doc · docs'})
  fireEvent.click(screen.getByRole('button',{name:'设为默认 docs'}))
  await screen.findByRole('treeitem',{name:'分支 · feature/doc · docs · 默认'})
  fireEvent.click(screen.getByRole('button',{name:'取消跟踪 docs'}))
  expect(send).toHaveBeenCalledTimes(3)
  fireEvent.click(screen.getByRole('button',{name:'确认取消跟踪'}))
  await screen.findByRole('treeitem',{name:'分支 · main · stable'})
  expect(screen.queryByRole('treeitem',{name:/feature\/doc/})).toBeNull()
  const target={workspace:'w',repository:'beta'}
  expect(send.mock.calls.map(([f])=>f.args)).toEqual([
    {...target,action:'status'},
    {...target,revision:'5',action:'track',...branch},
    {...target,revision:'6',action:'set_default',tracking:'docs'},
    {...target,revision:'7',action:'untrack',tracking:'docs'},
  ])
  expect(read.mock.calls.map(([frame])=>frame.op)).toEqual(['context'])
  await openVersions()
  expect(read.mock.calls.map(([frame])=>frame.op)).toEqual(['context','query'])
  expect(parseRoute(location.hash)?.context).toEqual(scope)
})
