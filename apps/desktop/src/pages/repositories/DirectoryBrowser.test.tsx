import { selectChoice } from '@/components/ui/selectChoice'
import {act,cleanup,fireEvent,render,screen,within} from '@testing-library/react'
import {afterEach,expect,test,vi} from 'vitest'
import type {DirectoryHost,DirectoryPage} from '../../api/directory'
import type {Management} from '../../api/repositoryManagement'
import {ManagedRepositories} from './ManagedRepositories'

afterEach(cleanup)
const grantScope={workspace:'w',repository:'repo'}
const page:DirectoryPage={...grantScope,release:'r1',commit:'c'.repeat(40),path:'',next:null,
  entries:[{name:'源码',directory:true},{name:'readme.md',directory:false}]}
function fixture(){
  const grant=new AbortController()
  const directory=new AbortController()
  const list=vi.fn<DirectoryHost['list']>()
  const management:Management={
    workspace:'w',repositories:['repo','other'],grant:grant.signal,close:()=>grant.abort(),
    directory:{...grantScope,grant:directory.signal,list},
    async request(args){
      return {workspace:'w',repository:args.repository,revision:'1',enabled:false,paused:false,
        interval_seconds:60,running:false,manual_pending:false,default_tracking:null,last_success:null,
        next_sync:null,failure:null,branches:[]}
    },
  }
  const view=(release?:string)=><ManagedRepositories management={management} workspace="w" release={release}/>
  return {grant,directory,list,view,management}
}
const button=(name:string)=>screen.getByRole('button',{name})
const tree=()=>within(screen.getByRole('tree',{name:'发布文件'}))
const press=(key:string)=>fireEvent.keyDown(document.activeElement!,{key})

test('no branch required; list on demand, page only the opened folder, and select without reading content',async()=>{
  const {list,view}=fixture()
  const next='a'.repeat(64)
  const nested={...page,path:'源码',entries:[{name:'a.cj',directory:false}]}
  list.mockResolvedValueOnce(page).mockResolvedValueOnce({...nested,next})
    .mockResolvedValueOnce({...nested,entries:[{name:'b.cj',directory:false}]})
  render(view('r1'))
  await screen.findByText('暂无跟踪目标')
  expect(list).not.toHaveBeenCalled()
  fireEvent.click(button('浏览文件'))
  const row=await tree().findByRole('treeitem',{name:'源码'})
  expect(screen.getByText('提交 · '+page.commit)).toBeTruthy()
  expect(row.tabIndex).toBe(0)
  act(()=>row.focus())
  press('ArrowRight')
  await tree().findByText('a.cj')
  fireEvent.click(tree().getByRole('button',{name:'加载更多'}))
  const file=await tree().findByRole('treeitem',{name:'b.cj'})
  press('ArrowDown')
  expect(document.activeElement).toBe(file)
  press('Enter')
  expect(file.getAttribute('aria-selected')).toBe('true')
  expect(screen.getByText('源码/b.cj')).toBeTruthy()
  press('ArrowLeft')
  expect(document.activeElement).toBe(row)
  press('ArrowLeft')
  expect(tree().queryByText('b.cj')).toBeNull()
  expect(list.mock.calls.map(([r,p,c])=>[r,p,c])).toEqual([
    ['r1','',null],['r1','源码',null],['r1','源码',next],
  ])
  fireEvent.click(button('收起文件'))
  expect(screen.queryByRole('tree',{name:'发布文件'})).toBeNull()
})

test('unpublished and mismatched grants lack entry; switching release or repository discards late results',async()=>{
  const {list,view,management}=fixture()
  let finish!:(value:DirectoryPage)=>void
  list.mockImplementationOnce(()=>new Promise(resolve=>{finish=resolve}))
    .mockResolvedValueOnce({...page,release:'r2',entries:[{name:'new',directory:false}]})
  const {rerender}=render(view())
  await screen.findByText('暂无跟踪目标')
  expect(screen.queryByText('浏览文件')).toBeNull()
  rerender(<ManagedRepositories workspace="w" management={{...management,directory:undefined}} release="r1"/>)
  expect(screen.queryByText('浏览文件')).toBeNull()
  rerender(view('r1'))
  fireEvent.click(button('浏览文件'))
  rerender(view('r2'))
  expect(list.mock.calls[0][3].aborted).toBe(true)
  fireEvent.click(button('浏览文件'))
  await tree().findByText('new')
  await act(async()=>finish(page))
  expect(tree().queryByText('readme.md')).toBeNull()
  selectChoice(screen.getByLabelText('管理仓库'),'other')
  await screen.findByText('暂无跟踪目标')
  expect(screen.queryByText('new')).toBeNull()
  expect(screen.queryByText('浏览文件')).toBeNull()
})

test.each(['grant','directory'] as const)('%s revocation aborts a pending child and erases all names',async key=>{
  const state=fixture()
  let finish!:(value:DirectoryPage)=>void
  state.list.mockResolvedValueOnce(page).mockImplementationOnce(()=>new Promise(resolve=>{finish=resolve}))
  render(state.view('r1'))
  fireEvent.click(button('浏览文件'))
  fireEvent.click(await tree().findByText('源码'))
  act(()=>state[key].abort())
  expect(state.list.mock.calls[1][3].aborted).toBe(true)
  await act(async()=>finish({...page,path:'源码'}))
  expect(screen.queryByText('readme.md')).toBeNull()
  expect(screen.queryByText('浏览文件')).toBeNull()
  if(key==='directory')expect(screen.getByLabelText('管理仓库')).toBeTruthy()
})

test('collapsing a folder aborts only its own read; a late response cannot replace the reopened directory',async()=>{
  const {list,view}=fixture()
  let finish!:(value:DirectoryPage)=>void
  list.mockResolvedValueOnce(page)
    .mockImplementationOnce(()=>new Promise<DirectoryPage>(resolve=>{finish=resolve}))
    .mockResolvedValueOnce({...page,path:'源码',entries:[]})
  render(view('r1'))
  fireEvent.click(button('浏览文件'))
  const folder=await tree().findByRole('treeitem',{name:'源码'})
  fireEvent.click(folder)
  fireEvent.click(folder)
  expect(list.mock.calls[1][3].aborted).toBe(true)
  fireEvent.click(folder)
  await tree().findByText('目录为空')
  await act(async()=>finish({...page,path:'源码',entries:[{name:'late',directory:false}]}))
  expect(tree().queryByText('late')).toBeNull()
  expect(tree().getByText('readme.md')).toBeTruthy()
})

test.each(['commit','duplicate','cursor'])('inconsistent %s on a later page clears the entire tree',async kind=>{
  const {list,view}=fixture()
  const next='d'.repeat(64)
  list.mockResolvedValueOnce({...page,next}).mockResolvedValueOnce({...page,
    commit:kind==='commit'?'b'.repeat(40):page.commit,next:kind==='cursor'?next:null,
    entries:[{name:kind==='duplicate'?'readme.md':'unexpected',directory:false}]})
  render(view('r1'))
  fireEvent.click(button('浏览文件'))
  fireEvent.click(await tree().findByText('加载更多'))
  await screen.findByText('目录不可用')
  expect(screen.queryByText('readme.md')).toBeNull()
  expect(screen.queryByText('unexpected')).toBeNull()
})
