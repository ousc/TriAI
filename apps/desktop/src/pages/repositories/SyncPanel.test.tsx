import { selectChoice } from '@/components/ui/selectChoice'
import {act,cleanup,fireEvent,render,screen,waitFor} from '@testing-library/react'
import {afterEach,expect,test,vi} from 'vitest'
import {ServiceError} from '../../api/contracts'
import {parseRoute} from '../../navigation/routes'
import {RepositoryList,type RepositoryHost} from './RepositoryList'
import {SyncPanel} from './SyncPanel'
import {createSyncHost,validBranch,type SyncHost,type SyncStatus,type TrackedBranch} from './sync'

afterEach(()=>{cleanup();history.replaceState(null,'','/')})
const scope={workspace:'w',repository:'r'}
const first:TrackedBranch={tracking:'primary',selection:{branch:'main'},profile:'p1',dependencies:'deps1',
  generation:'2',remote_commit:'b'.repeat(40),published_commit:'a'.repeat(40),release:'old',missing:false,
  last_success:'1700000000',failure:null}
const second:TrackedBranch={...first,tracking:'staging',selection:{branch:'develop'},missing:true,
  remote_commit:null,failure:'MISSING',profile:'p2',dependencies:'deps2'}
const base:SyncStatus={...scope,revision:'9007199254740995',enabled:true,paused:false,interval_seconds:60,
  running:false,manual_pending:false,default_tracking:'primary',last_success:'1700000000',next_sync:'1700000060',
  failure:null,branches:[first,second]}
const click=(name:string)=>fireEvent.click(screen.getByRole('button',{name}))
const change=(label:string,value:string)=>fireEvent.change(screen.getByLabelText(label),{target:{value}})
function catalog(synchronization?:RepositoryHost['synchronization']):RepositoryHost{
  return {synchronization,async list(){return {revision:'r',repositories:[{id:'r',name:'code',path:'path'}]}},
    pickDirectory:vi.fn(),bind:vi.fn(),unbind:vi.fn()}
}

test('no management port or another workspace cannot issue repository requests',async()=>{
  const request=vi.fn()
  for(const host of [catalog(),catalog({workspace:'wrong',request})]){
    const view=render(<RepositoryList workspace="w" host={host}/>)
    fireEvent.click(await screen.findByRole('button',{name:'分支与同步 code'}))
    await screen.findByText('分支与同步不可用')
    expect(screen.queryByText('立即同步')).toBeNull()
    expect(request).not.toHaveBeenCalled()
    view.unmount()
  }
})

test('typed management request, validated interval and no optimistic save or stale overwrite',async()=>{
  let resolve!:(value:unknown)=>void
  const send=vi.fn<Parameters<typeof createSyncHost>[1]>()
    .mockResolvedValueOnce({id:'sync-1',result:base})
    .mockImplementationOnce(()=>new Promise<unknown>(finish=>{resolve=finish}))
    .mockResolvedValueOnce({id:'sync-3',error:'STALE_PARENT'})
  const host=catalog(createSyncHost('w',send))
  render(<RepositoryList workspace="w" host={host}/>)
  fireEvent.click(await screen.findByRole('button',{name:'分支与同步 code'}))
  await screen.findByText('应用周期')
  expect(send.mock.calls[0][0]).toEqual({id:'sync-1',op:'repository_sync',args:{...scope,action:'status'}})
  for (const value of ['0','1.5','31536001']) {
    change('周期（秒）',value)
    click('应用周期')
  }
  expect(send).toHaveBeenCalledTimes(1)
  change('周期（秒）','90')
  click('应用周期')
  expect(screen.getByText(/已启用 · 60 秒/)).toBeTruthy()
  expect(send.mock.calls[1][0].args).toEqual({...scope,action:'configure',revision:base.revision,
    enabled:true,paused:false,interval_seconds:90})
  await act(async()=>resolve({id:'sync-2',result:{...base,interval_seconds:90,revision:'9007199254740996'}}))
  await screen.findByText(/已启用 · 90 秒/)
  click('暂停定时同步')
  await screen.findByText(/跟踪配置已变化/)
  expect(send.mock.calls[2][0].args).toMatchObject({revision:'9007199254740996',paused:true})
  expect(screen.queryByText(/已暂停/)).toBeNull()
})

test('missing branches require explicit rebind, and removal never changes the pinned read',async()=>{
  history.replaceState(null,'','/#/repositories?workspace=w&release=old')
  const request=vi.fn<SyncHost['request']>().mockResolvedValueOnce(base)
    .mockResolvedValueOnce({...base,revision:'9007199254740996',branches:[first,
      {...second,missing:false,selection:{branch:'next'},failure:null}]})
    .mockResolvedValueOnce({...base,revision:'9007199254740997',branches:[first]})
  render(<SyncPanel scope={scope} host={{request}}/>)
  await screen.findByText('引用失联')
  expect(screen.getByRole('button',{name:'重绑 staging'}).textContent).toBe('重绑')
  expect(screen.getByRole('button',{name:'设为默认 staging'}).textContent).toBe('设为默认')
  expect(screen.getByRole('button',{name:'取消跟踪 staging'}).textContent).toBe('取消跟踪')
  expect(screen.getAllByText('a'.repeat(40))).toHaveLength(2)
  click('重绑 staging')
  change('分支短名','next')
  expect(request).toHaveBeenCalledOnce()
  click('确认重绑')
  await screen.findByText('next')
  expect(request.mock.calls[1][0]).toEqual({...scope,revision:base.revision,action:'rebind',tracking:'staging',
    selection:{branch:'next'},profile:'p2',dependencies:'deps2'})
  click('取消跟踪 staging')
  expect(request).toHaveBeenCalledTimes(2)
  click('确认取消跟踪')
  await waitFor(()=>expect(screen.queryByText('next')).toBeNull())
  expect(parseRoute(location.hash)?.context?.release).toBe('old')
})

test('pinning uses full commits, failure is redacted and does not advance published commit',async()=>{
  const request=vi.fn<SyncHost['request']>().mockResolvedValueOnce({...base,branches:[first],failure:'OFFLINE'})
    .mockRejectedValueOnce(Error('ssh://secret'))
  render(<SyncPanel scope={scope} host={{request}}/>)
  await screen.findByText(/网络不可用/)
  click('添加跟踪')
  change('跟踪标识','pinned')
  selectChoice(screen.getByLabelText('跟踪方式'),'commit')
  expect(screen.queryByText(/提交号须为/)).toBeNull()
  change('构建配置标识','release')
  change('依赖快照标识','deps3')
  change('完整提交号','abcdef')
  expect(screen.getByLabelText('完整提交号').getAttribute('aria-invalid')).toBe('true')
  expect(screen.getByText(/提交号须为/)).toBeTruthy()
  click('确认添加跟踪')
  expect(request).toHaveBeenCalledOnce()
  change('完整提交号','c'.repeat(64))
  expect(screen.queryByText(/提交号须为/)).toBeNull()
  click('确认添加跟踪')
  await screen.findByText(/未能核对同步状态/)
  expect(request.mock.calls[1][0]).toMatchObject({action:'track',selection:{commit:'c'.repeat(64)}})
  expect(screen.queryByText(/secret/)).toBeNull()
  expect(screen.getByText('a'.repeat(40))).toBeTruthy()
})

test('wrong identity and revocation leave no branch content',async()=>{
  const request=vi.fn<SyncHost['request']>().mockResolvedValueOnce({...base,repository:'other'})
    .mockResolvedValueOnce(base).mockRejectedValueOnce(new ServiceError('FORBIDDEN'))
  render(<SyncPanel scope={scope} host={{request}}/>)
  await screen.findByText(/未能核对同步状态/)
  expect(screen.queryByText('main')).toBeNull()
  click('刷新同步状态')
  await screen.findByText('main')
  click('刷新同步状态')
  await screen.findByText(/当前授权无法访问/)
  expect(screen.queryByText('main')).toBeNull()
  expect(screen.queryByText('刷新同步状态')).toBeNull()
})
test('reject unsafe branch syntax and accept a short unicode branch',()=>{
  for (const invalid of ['HEAD','@','refs/heads/main','a..b','x/.y','a.lock','-x','a b','a\u0080','字'.repeat(400)])
    expect(validBranch(invalid)).toBe(false)
  expect(validBranch('feature/资料')).toBe(true)
})

test('explicit demonstration isolates scheduling, default selection and cancellation in memory',async()=>{
  const {sampleSynchronization}=await import('./sampleSync')
  const host=sampleSynchronization()
  const example={workspace:'fixture',repository:'one'}
  render(<SyncPanel scope={example} host={host}/>)
  await screen.findByText('立即同步')
  click('关闭定时同步')
  await screen.findByText('启用定时同步')
  click('启用定时同步')
  await screen.findByText('暂停定时同步')
  click('暂停定时同步')
  await screen.findByText('恢复定时同步')
  click('恢复定时同步')
  await screen.findByText('暂停定时同步')
  click('立即同步')
  await screen.findByText('取消本次同步')
  expect(screen.getByText('手动同步排队中')).toBeTruthy()
  click('取消本次同步')
  await screen.findByText(/同步已取消/)
  click('重绑 stable')
  change('分支短名','stable-v2')
  click('确认重绑')
  await screen.findByText('stable-v2')
  click('设为默认 stable')
  await screen.findByText('stable · 默认')
  const other=await host.request({...example,repository:'two',action:'status'},new AbortController().signal)
  expect(other.default_tracking).toBe('main')
  expect(other.revision).toBe('1')
})

test('only confirmed execution animates, with no extra keyboard stops',async()=>{
  const focused=vi.spyOn(document,'hasFocus').mockReturnValue(true)
  const visible=vi.spyOn(document,'hidden','get').mockReturnValue(false)
  vi.stubGlobal('IntersectionObserver',undefined)
  try {
    const request=vi.fn<SyncHost['request']>()
      .mockResolvedValueOnce({...base,manual_pending:true})
      .mockResolvedValueOnce({...base,running:true})
      .mockResolvedValueOnce({...base,paused:true})
      .mockResolvedValueOnce({...base,failure:'BUILD_FAILED'})
      .mockResolvedValueOnce({...base,running:true,failure:'BUILD_FAILED'})
      .mockResolvedValueOnce(base)
      .mockResolvedValueOnce({...base,running:true})
      .mockRejectedValueOnce(new ServiceError('UNAVAILABLE'))
    const {container}=render(<SyncPanel scope={scope} host={{request}}/>)
    const scene=()=>container.querySelector('.tri-scene-sync')
    await screen.findByText('手动同步排队中')
    expect(scene()?.getAttribute('data-motion')).toBe('paused')
    for(const expected of ['running','paused','paused','running','paused','running','paused']){
      await act(async()=>{click('刷新同步状态')})
      expect(scene()?.getAttribute('data-motion')).toBe(expected)
      expect(scene()?.querySelector('button,[tabindex]')).toBeNull()
    }
    expect(screen.getByText('未能核对同步状态')).toBeTruthy()
  } finally {
    focused.mockRestore()
    visible.mockRestore()
    vi.unstubAllGlobals()
  }
})

test('a closing repository panel aborts a pending read',async()=>{
  const request=vi.fn<SyncHost['request']>().mockImplementation(()=>new Promise(()=>{}))
  const mounted=render(<SyncPanel scope={scope} host={{request}}/>)
  await screen.findByText(/正在核对同步状态/)
  mounted.unmount()
  expect(request.mock.calls[0][1].aborted).toBe(true)
})

test('a refresh exposes loading outside the busy fieldset and announces only confirmed sync changes',async()=>{
  let finish!:(data:SyncStatus)=>void
  const request=vi.fn<SyncHost['request']>().mockResolvedValueOnce(base)
    .mockImplementationOnce(()=>new Promise(resolve=>{finish=resolve}))
    .mockResolvedValueOnce({...base,manual_pending:true})
  render(<SyncPanel scope={scope} host={{request}}/>)
  const live=await screen.findByText('同步空闲，周期 60 秒，跟踪目标 2 个')
  const before=live.firstChild
  click('刷新同步状态')
  const loading=screen.getByText('正在核对同步状态…')
  expect(loading.closest('[aria-busy="true"]')).toBeNull()
  expect(screen.getByText('应用周期').closest('fieldset[aria-busy=true]')).toBeTruthy()
  await act(async()=>finish({...base}))
  expect(live.firstChild).toBe(before)
  click('立即同步')
  await waitFor(()=>expect(live.textContent).toBe('已加入同步队列，周期 60 秒，跟踪目标 2 个'))
  expect(live.getAttribute('aria-live')).toBe('polite')
})
