import {cleanup,fireEvent,render,screen} from '@testing-library/react'
import {afterEach,beforeEach,expect,test,vi} from 'vitest'
import {BrowserCatalog} from '../../browser-dev/Catalog'
import {RepositoryCatalog} from './PublishedCatalog'
import type {SyncStatus} from './sync'

beforeEach(()=>vi.stubGlobal('ResizeObserver',class{observe(){} unobserve(){} disconnect(){}}))
afterEach(()=>{cleanup();vi.unstubAllGlobals();localStorage.clear()})

test('schedule route reads the managed branches and handles a failed read without showing an empty list',async()=>{
  const name='demo',branch='main',rows=[{name,url:null,branches:[branch]}]
  let unavailable=true
  vi.stubGlobal('fetch',vi.fn(async(path:string)=>{
    if(path==='/__triai/local')return {ok:true,json:async()=>({result:[{name,branches:[{name:branch,commit:'a'.repeat(40)}]}]})}
    if(path!=='/__triai/sync'||unavailable)throw Error()
    return {ok:true,json:async()=>({result:[{name,branch,time:'08:13'}]})}
  }))
  render(<BrowserCatalog rows={rows} view="schedule" onAdd={vi.fn()} save={()=>true}/>)
  const retry=await screen.findByText('未能读取同步计划')
  expect(screen.queryByText('暂无同步计划')).toBeNull()
  expect(screen.queryByText('导出 JSON')).toBeNull()
  unavailable=false
  fireEvent.click(retry)
  await screen.findByText('每日 08:13 · 编辑')
  expect(screen.queryByText('添加计划')).toBeNull()
})
test('desktop sidebar shows a plan page and pauses the selected plan using its current revision',async()=>{
  const status:SyncStatus={workspace:'w',repository:'r',revision:'8',enabled:true,paused:false,interval_seconds:60,
    running:false,manual_pending:false,default_tracking:'primary',last_success:null,next_sync:null,failure:null,branches:[]}
  const request=vi.fn(async(args:{action:string})=>({...status,paused:args.action==='configure'}))
  const management={request,workspace:'w',repositories:['r'],grant:new AbortController().signal,close:vi.fn()}
  render(<RepositoryCatalog items={[]} management={management} catalog={{schedule:true,filter:'all'}}/>)
  fireEvent.click(await screen.findByRole('switch',{name:'启用计划 r'}))
  await screen.findByText(/已暂停/)
  expect(screen.queryByRole('dialog')).toBeNull()
  expect(request).toHaveBeenCalledWith(expect.objectContaining({action:'configure',revision:'8',repository:'r',paused:true}),expect.anything())
})
