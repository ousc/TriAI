import { afterEach, expect, test, vi } from 'vitest'
import { act, cleanup, fireEvent, render, screen } from '@testing-library/react'
import { TasksPage, type Snapshot, type TasksHost, type Task } from './TasksPage'

afterEach(cleanup)
const context={workspace:'w',release:'stable'}
const task:Task={id:'one',target:'tip',status:'running',stage:'提取',diagnostics:['定位失败'],allowed:['cancel']}
function setup() {
  const listeners:Array<{emit:(s:Snapshot)=>void;close:()=>void;signal:AbortSignal}>=[]
  const request=vi.fn(async()=>{})
  const host:TasksHost={request,subscribe(_,emit,close,signal){listeners.push({emit,close,signal})}}
  render(<TasksPage context={context} host={host} selection="one"/>)
  function send(sequence:string,tasks:Task[],i=0) {
    act(()=>listeners[i].emit({...context,sequence,tasks,target:tasks[0].target}))
  }
  return {send,listeners,request}
}
test('cancel acknowledgement does not change the published state until confirmed',async()=>{
  const {send,request}=setup()
  send('1',[task])
  await act(async()=>{fireEvent.click(screen.getByText('取消任务'))})
  expect(request).toHaveBeenCalledWith({...context,id:'one',sequence:'1',target:'tip',action:'cancel'},expect.anything())
  expect(screen.getByText('等待取消确认')).toBeTruthy()
  expect(screen.queryByText(/已取消/)).toBeNull()
  send('2',[{...task,status:'cancelled',allowed:[]}])
  expect(screen.getByText(/已取消/)).toBeTruthy()
})
test('out-of-order updates and a retired connection cannot replace a newer target or release',async()=>{
  const {send,listeners,request}=setup()
  const partial:Task={...task,status:'partial',allowed:['retry']}
  send('9007199254740993',[partial])
  send('9007199254740992',[{...task,target:'older'}])
  expect(screen.getByText(/部分失败/)).toBeTruthy()
  expect(screen.getByText(/当前可查发布 · stable/)).toBeTruthy()
  await act(async()=>{fireEvent.click(screen.getByText('重试任务'))})
  expect(request).toHaveBeenCalledOnce()
  act(()=>listeners[0].close())
  expect(listeners[0].signal.aborted).toBe(true)
  fireEvent.click(screen.getByText('重新连接'))
  send('9007199254740994',[{...task,id:'two',target:'new',previous:'one'}],1)
  send('9007199254740995',[task])
  expect(screen.getByText(/目标修订 · new/)).toBeTruthy()
  expect(screen.getByText(/前序任务 · one/)).toBeTruthy()
})

test('reconnect holds actions until the same sequence is confirmed, denial removes diagnostics',async()=>{
  const {send,listeners}=setup()
  send('3',[task])
  act(()=>listeners[0].close())
  fireEvent.click(screen.getByText('重新连接'))
  expect((screen.getByText('取消任务') as HTMLButtonElement).disabled).toBe(true)
  send('3',[task],1)
  expect((screen.getByText('取消任务') as HTMLButtonElement).disabled).toBe(false)
  cleanup()
  const {ServiceError}=await import('../../api/contracts')
  const host:TasksHost={subscribe(_,emit){emit({...context,sequence:'4',target:task.target,tasks:[task]})},
    async read(){throw new ServiceError('FORBIDDEN')}}
  render(<TasksPage context={context} host={host}/>)
  await screen.findByText(/当前授权无法访问/)
  expect(screen.queryByText('定位失败')).toBeNull()
  expect(screen.queryByText('重新连接')).toBeNull()
})
