import {act,cleanup,fireEvent,render,screen,within} from '@testing-library/react'
import {afterEach,expect,test,vi} from 'vitest'
import type {Management} from '../../api/repositoryManagement'
import {parseRoute} from '../../navigation/routes'
import {ManagedRepositories} from './ManagedRepositories'
import type {SyncStatus,TrackedBranch,SyncRequest} from './sync'

afterEach(()=>{cleanup();history.replaceState(null,'','/')})

const branch:TrackedBranch={tracking:'stable',selection:{branch:'feature/long/name'},profile:'dev',
  dependencies:'base',generation:'1',remote_commit:'f'.repeat(40),published_commit:'a'.repeat(40),
  release:'first',missing:false,last_success:null,failure:null}
const fixed:TrackedBranch={...branch,tracking:'locked',selection:{commit:'c'.repeat(64)},
  dependencies:'pin',published_commit:'c'.repeat(64),release:'second'}
function status(repository:string):SyncStatus {
  return {workspace:'w',repository,revision:'1',enabled:true,paused:false,running:false,
    interval_seconds:60,manual_pending:false,next_sync:null,default_tracking:'stable',
    last_success:null,failure:null,branches:[branch,fixed]}
}
function setup(){
  const grant=new AbortController()
  const request=vi.fn(async(args:SyncRequest,_signal:AbortSignal)=>status(args.repository))
  const management:Management={workspace:'w',repositories:['alpha','beta'],grant:grant.signal,request,
    close:()=>grant.abort()}
  render(<ManagedRepositories workspace="w" management={management}/>)
  return {request,grant}
}
const row=(name:string)=>screen.getByRole('treeitem',{name})
const details=()=>within(screen.getByRole('region',{name:'所选跟踪目标'}))
const press=(key:string)=>fireEvent.keyDown(document.activeElement!,{key})

test('keyboard navigation keeps slash-delimited refs intact and opens only the selected release',async()=>{
  const {request}=setup()
  await screen.findByRole('tree',{name:'仓库与版本'})
  const root=row('仓库 · alpha')
  act(()=>root.focus())
  press('ArrowLeft')
  expect(root.getAttribute('aria-expanded')).toBe('false')
  expect(screen.getAllByRole('treeitem')).toHaveLength(2)
  press('ArrowRight')
  press('ArrowRight')
  const first=row('分支 · feature/long/name · stable · 默认')
  expect(document.activeElement).toBe(first)
  expect(first.getAttribute('aria-selected')).toBe('true')
  press('ArrowDown')
  const commit=row('固定提交 · '+'c'.repeat(64)+' · locked')
  expect(document.activeElement).toBe(commit)
  press('Enter')
  expect(commit.getAttribute('aria-selected')).toBe('true')
  expect(details().getByText('pin')).toBeTruthy()
  expect(request).toHaveBeenCalledOnce()
  press('ArrowLeft')
  expect(document.activeElement).toBe(root)
  press('End')
  expect(document.activeElement).toBe(row('仓库 · beta'))
  press('Home')
  expect(document.activeElement).toBe(root)
  fireEvent.click(details().getByRole('button',{name:'查看此发布'}))
  expect(parseRoute(location.hash)).toEqual({page:'overview',context:{workspace:'w',release:'second'}})
})

test('repository expansion loads only the chosen grant and revocation removes all rows',async()=>{
  const {request,grant}=setup()
  await screen.findByRole('tree')
  expect(request.mock.calls.map(([a])=>a.repository)).toEqual(['alpha'])
  request.mockResolvedValueOnce({...status('beta'),branches:[],default_tracking:null})
  fireEvent.click(row('仓库 · beta'))
  await screen.findByText('0 个跟踪目标')
  expect(request.mock.calls.map(([a])=>a)).toEqual(['alpha','beta'].map(repository=>({
    workspace:'w',repository,action:'status'})))
  expect(row('仓库 · beta').getAttribute('aria-expanded')).toBe('true')
  expect(screen.queryByRole('region',{name:'所选跟踪目标'})).toBeNull()
  act(()=>grant.abort())
  expect(screen.queryByRole('tree')).toBeNull()
  expect(screen.getByText('仓库管理授权已撤销')).toBeTruthy()
})

test('a disappeared ref keeps only its verified historical release, removal drops its selection',async()=>{
  const {request}=setup()
  await screen.findByRole('tree')
  fireEvent.click(row('固定提交 · '+'c'.repeat(64)+' · locked'))
  request.mockResolvedValueOnce({...status('alpha'),revision:'2',branches:[branch,
    {...fixed,missing:true,remote_commit:null,failure:'MISSING'}]})
  fireEvent.click(screen.getByRole('button',{name:'刷新同步状态'}))
  await screen.findByRole('button',{name:'查看历史发布'})
  expect(details().getByText('second')).toBeTruthy()
  request.mockResolvedValueOnce({...status('alpha'),revision:'3',branches:[branch]})
  fireEvent.click(screen.getByRole('button',{name:'刷新同步状态'}))
  await screen.findByText('1 个跟踪目标')
  expect(details().getByText('first')).toBeTruthy()
  expect(screen.queryByRole('treeitem',{name:/locked/})).toBeNull()
})

test('refresh blocks release navigation and an old response cannot populate another repository',async()=>{
  const {request}=setup()
  await screen.findByRole('tree')
  let finish!:(data:SyncStatus)=>void
  request.mockImplementationOnce(()=>new Promise<SyncStatus>(resolve=>{finish=resolve}))
  fireEvent.click(screen.getByRole('button',{name:'刷新同步状态'}))
  const open=details().getByRole('button',{name:'查看此发布'}) as HTMLButtonElement
  expect(open.disabled).toBe(true)
  fireEvent.click(open)
  expect(location.hash).toBe('')
  request.mockResolvedValueOnce({...status('beta'),branches:[],default_tracking:null})
  fireEvent.click(row('仓库 · beta'))
  await screen.findByText('0 个跟踪目标')
  expect(request.mock.calls[1][1].aborted).toBe(true)
  await act(async()=>finish({...status('alpha'),revision:'5'}))
  expect(row('仓库 · beta').getAttribute('aria-expanded')).toBe('true')
  expect(screen.queryByRole('region',{name:'所选跟踪目标'})).toBeNull()
})

test('a deep link must match a granted name exactly and resolve again on grant replacement',async()=>{
  const grant=new AbortController()
  const request=vi.fn(async(args:SyncRequest)=>status(args.repository))
  const management:Management={workspace:'w',repositories:['alpha','beta'],grant:grant.signal,request,close:()=>grant.abort()}
  const view=(selection:string,owner=management)=>
    <ManagedRepositories workspace="w" management={owner} selection={selection} release="first"/>
  const {rerender}=render(view('beta'))
  await screen.findByRole('tree')
  expect(row('仓库 · beta').getAttribute('aria-current')).toBe('true')
  expect(request.mock.calls.map(([args])=>args.repository)).toEqual(['beta'])
  rerender(view('BETA'))
  await screen.findByRole('tree')
  expect(row('仓库 · alpha').getAttribute('aria-current')).toBe('true')
  const other=new AbortController()
  rerender(view('beta',{...management,grant:other.signal,repositories:['gamma'],close:()=>other.abort()}))
  await screen.findByRole('tree')
  expect(screen.getByRole('heading',{name:'gamma'})).toBeTruthy()
  expect(screen.queryByLabelText('管理仓库')).toBeNull()
  expect(screen.queryByLabelText('搜索仓库')).toBeNull()
  expect(request.mock.calls.map(([args])=>args.repository)).toEqual(['beta','alpha','gamma'])
  act(()=>grant.abort())
  expect(row('仓库 · gamma')).toBeTruthy()
  act(()=>other.abort())
  expect(screen.queryByRole('tree')).toBeNull()
})

test('filtering stays local until a matching repository is explicitly chosen',async()=>{
  const grant=new AbortController()
  const request=vi.fn(async(args:SyncRequest)=>status(args.repository))
  const management:Management={workspace:'w',repositories:['alpha','beta','gamma'],grant:grant.signal,request,close:()=>grant.abort()}
  render(<ManagedRepositories workspace="w" management={management}/>)
  await screen.findByRole('tree')
  const input=screen.getByLabelText('搜索仓库')
  fireEvent.change(input,{target:{value:'unlisted'}})
  expect(screen.getByText('没有匹配的仓库')).toBeTruthy()
  expect(row('仓库 · alpha')).toBeTruthy()
  fireEvent.keyDown(input,{key:'Escape'})
  expect(row('仓库 · gamma')).toBeTruthy()
  fireEvent.change(input,{target:{value:'ETA'}})
  expect(screen.queryByRole('treeitem',{name:'仓库 · gamma'})).toBeNull()
  expect(row('仓库 · beta')).toBeTruthy()
  fireEvent.keyDown(input,{key:'Enter',isComposing:true})
  expect(request).toHaveBeenCalledOnce()
  fireEvent.keyDown(input,{key:'Enter'})
  await screen.findByRole('tree')
  expect(row('仓库 · beta').getAttribute('aria-current')).toBe('true')
  expect(request.mock.calls.map(([args])=>args.repository)).toEqual(['alpha','beta'])
  expect(screen.getByLabelText('搜索仓库').getAttribute('value')).toBe('')
})

test('changing the repository view keeps the selected branch and its authorized status',async()=>{
  const {request}=setup()
  await screen.findByRole('tree')
  fireEvent.click(screen.getByRole('treeitem',{name:/固定提交.*locked/}))
  fireEvent.click(screen.getByRole('button',{name:'表格视图'}))
  expect(screen.getByRole('table',{name:'仓库与版本'})).toBeTruthy()
  expect(details().getByText('second')).toBeTruthy()
  fireEvent.click(screen.getByRole('button',{name:'卡片视图'}))
  expect(screen.getByRole('treeitem',{name:/固定提交.*locked/}).getAttribute('aria-selected')).toBe('true')
  expect(request).toHaveBeenCalledTimes(1)
})
