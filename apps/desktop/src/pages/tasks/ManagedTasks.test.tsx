import { selectChoice } from '@/components/ui/selectChoice'
import {act,cleanup,fireEvent,render,screen,waitFor} from '@testing-library/react'
import {afterEach,expect,test,vi} from 'vitest'
import {DesktopApp} from '../../App'
import {navigate} from '../../navigation/routes'
import type {NativeBridge} from '../../api/native'
import {repositoryManagement,type JobFrame,type RepositoryBridge} from '../../api/repositoryManagement'
import {advance,readJobs} from './jobs'

const scope={workspace:'w',repository:'alpha'}
const context={workspace:'w',release:'stable'}
const one='j'+'b'.repeat(64)+'-7-9',two='j'+'b'.repeat(64)+'-7-10'
const state=(sequence:string,phase:string,reset=false,revision='155')=>({
  sequence,gap:reset,events:[JSON.stringify({sequence,phase,reset,revision})],
})
function setup(answer:(frame:JobFrame)=>unknown,{published=true,generation='g'}={}){
  const request=vi.fn(async(frame:JobFrame)=>({id:frame.id,result:await answer(frame)}))
  const revoke=new Set<(type:'revoked')=>void>()
  const repository:RepositoryBridge={workspace:'w',protocol:1,generation,repositories:['alpha','beta'],
    subscribe(fn){revoke.add(fn);return ()=>revoke.delete(fn)},task:request,send:vi.fn()}
  const reader:NativeBridge={workspace:'w',protocol:1,generation:'g',subscribe:()=>()=>{},cancel:vi.fn(),
    async send({id,op}){
      if(op==='context')return published?{id,result:{...context,rule_version:'triai/1',targets:[],snapshots:[],changes:[]}}:
        {id,error:'NO_RELEASE'}
      if(op==='query')return {id,result:{...context,result:{op:'select',rows:[['1','7','1']],next_cursor:null}}}
      return {id,error:'BAD_QUERY'}
    }}
  vi.stubGlobal('triAI',reader)
  vi.stubGlobal('triAIRepositories',repository)
  navigate({page:'tasks',context:published?context:undefined,selection:published?two:undefined})
  return {repository,request,retire:()=>act(()=>revoke.forEach(fn=>fn('revoked')))}
}
afterEach(()=>{cleanup();vi.unstubAllGlobals();history.replaceState(null,'','/')})

test('missing matching authority reads only published relations',async()=>{
  const {request}=setup(()=>({job_ids:[one]}),{generation:'stale'})
  render(<DesktopApp/>)
  await screen.findByText('完成无结果')
  expect(request).not.toHaveBeenCalled()
  expect(screen.queryByLabelText('任务仓库')).toBeNull()
})

test('cancel waits for its event, retry binds a different handle, and the pinned release stays readable',async()=>{
  let acknowledge!:(value:unknown)=>void
  let cancelled=false,retried=false
  const {request,retire}=setup(({op,args})=>{
    if(op==='jobs')return {job_ids:retried?[one,two]:[one]}
    if(op==='job_cancel'){cancelled=true;return {cancelled:true}}
    if(op==='job_retry'){retried=true;return {job_id:two}}
    if('job_id' in args&&args.job_id===two)return state('1','queued',false,'156')
    if(cancelled)return new Promise(resolve=>{acknowledge=resolve})
    return state('1','queued')
  })
  render(<DesktopApp/>)
  fireEvent.click(await screen.findByText('取消任务'))
  await waitFor(()=>expect(acknowledge).toBeTypeOf('function'))
  expect(screen.getByText('等待取消确认')).toBeTruthy()
  expect(screen.queryByText(/已取消/)).toBeNull()
  await act(async()=>acknowledge(state('2','cancelled')))
  fireEvent.click(await screen.findByText('重试任务'))
  await screen.findByText('前序任务 · '+one)
  expect(screen.getByText('目标修订 · 156 · 排队中')).toBeTruthy()
  expect(screen.getByText('完成无结果')).toBeTruthy()
  expect(screen.queryByText('重试任务')).toBeNull()
  const frames=request.mock.calls.map(([f])=>f)
  expect(frames.filter(f=>f.op==='job_retry'||f.op==='job_cancel').map(f=>f.args))
    .toEqual([{...scope,job_id:one},{...scope,job_id:one}])
  expect(frames.some(f=>'after' in f.args&&f.args.after==='1')).toBe(true)
  expect(frames.every(f=>/^task-[1-9][0-9]{0,122}$/.test(f.id))).toBe(true)
  retire()
  expect(screen.queryByText(two)).toBeNull()
  expect(screen.getByText('完成无结果')).toBeTruthy()
})

test('before first publication, changing repository and revocation suppress late reads',async()=>{
  let done!:(value:unknown)=>void
  const {retire,request}=setup(({args})=>args.repository==='alpha'?new Promise(resolve=>{done=resolve}):{job_ids:[]},
    {published:false})
  render(<DesktopApp/>)
  const selector=await screen.findByLabelText('任务仓库')
  await waitFor(()=>expect(done).toBeTypeOf('function'))
  selectChoice(selector,'beta')
  const empty=await screen.findByText('暂无任务')
  expect(empty.parentElement?.querySelector('.tri-scene-sync')?.getAttribute('data-motion')).toBe('static')
  await act(async()=>done({job_ids:[one]}))
  expect(request.mock.calls.map(([f])=>f.op)).toEqual(['jobs','jobs'])
  retire()
  expect(screen.queryByLabelText('任务仓库')).toBeNull()
})

test('resume reads only this job cursor and re-reads a gap, rejecting cross-scope requests',async()=>{
  const {repository,request}=setup(({op,args})=>{
    if(op==='jobs')return {job_ids:[one]}
    return 'after' in args&&args.after==='0'?state('5','completed',true):state('4','indexing',true)
  })
  const signal=new AbortController().signal
  const management=repositoryManagement('w','g',signal,()=>signal,repository)!
  const port=management.task!
  await expect(port('jobs',{...scope,workspace:'foreign'},signal)).rejects.toMatchObject({code:'FORBIDDEN'})
  await expect(port('job_cancel',{...scope,repository:'other',job_id:one},signal)).rejects.toMatchObject({code:'FORBIDDEN'})
  const previous=advance(one,undefined,state('1','queued'))
  const result=await readJobs(port,scope,signal,[previous],12)
  expect(result.jobs[0].phase).toBe('completed')
  expect(request.mock.calls.map(([f])=>f.args)).toEqual([scope,{...scope,job_id:one,after:'1'},{...scope,job_id:one,after:'0'}])
  management.close()
  await expect(port('jobs',scope,signal)).rejects.toMatchObject({code:'FORBIDDEN'})
})

test('out of order, wrong revision, handle reuse and post-terminal events fail closed',()=>{
  const first=advance(one,undefined,state('1','queued'))
  const cancelled=advance(one,first,state('2','cancelled'))
  expect(()=>advance(one,first,state('3','capturing'))).toThrow('BAD_FRAME')
  expect(()=>advance(one,first,state('2','capturing',false,'999'))).toThrow('BAD_FRAME')
  expect(()=>advance(two,first,state('2','capturing'))).toThrow('BAD_FRAME')
  expect(()=>advance(one,cancelled,state('3','analyzing'))).toThrow('BAD_FRAME')
  expect(()=>advance(one,cancelled,state('4','completed',true))).toThrow('BAD_FRAME')
})

test('index activity opens from the footer without a task tab',async()=>{
  setup(({op,args})=>op==='jobs'?{job_ids:args.repository==='alpha'?[one]:[]}:state('1','queued'))
  navigate({page:'overview',context})
  render(<DesktopApp/>)
  const status=await screen.findByRole('button',{name:/alpha · 排队中/})
  expect(screen.queryByRole('button',{name:'任务'})).toBeNull()
  expect(screen.getByRole('progressbar',{name:'索引更新'})).toBeTruthy()
  fireEvent.click(status)
  await screen.findByRole('dialog',{name:'索引活动'})
  await screen.findByRole('button',{name:'取消任务'})
  fireEvent.click(screen.getByRole('button',{name:'关闭'}))
  expect(screen.queryByRole('dialog')).toBeNull()
})
