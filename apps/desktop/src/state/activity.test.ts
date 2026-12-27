import {expect,test,vi} from 'vitest'
import {activityStream} from './activity'
import type {Snapshot,TasksHost} from '../pages/tasks/TasksPage'

test('authoritative reconnect, interleaved generations and failed publication retain the pinned reader',async()=>{
  const context={workspace:'w',release:'stable'}
  function snapshot(sequence:string,generation:string):Snapshot {
    return {...context,sequence,generation,target:'target-'+generation,tasks:[]}
  }
  const streams:{emit:(s:Snapshot)=>void;lost:()=>void;signal:AbortSignal}[]=[]
  const read=vi.fn<NonNullable<TasksHost['read']>>()
    .mockResolvedValueOnce(snapshot('1','1')).mockResolvedValueOnce(snapshot('9','3'))
  const host:TasksHost={read,subscribe(_,emit,lost,signal){streams.push({emit,lost,signal})}}
  const accepted:Snapshot[]=[]
  const offline=vi.fn()
  const stream=activityStream<Snapshot>(context,host,s=>accepted.push(s),offline)
  stream.connect()
  stream.connect()
  expect(streams).toHaveLength(1)
  streams[0].emit(snapshot('2','2'))
  streams[0].emit({...snapshot('3','2'),tasks:[{id:'t',target:'target-2',stage:'build',status:'failed',diagnostics:[],allowed:[]}]})
  streams[0].emit(snapshot('4','1'))
  streams[0].emit({...snapshot('5','3'),workspace:'other'})
  await Promise.resolve()
  expect(accepted.map(s=>s.sequence)).toEqual(['2','3'])
  expect(accepted.at(-1)?.release).toBe('stable')
  streams[0].lost();streams[0].lost()
  expect(offline).toHaveBeenCalledOnce()
  expect(streams[0].signal.aborted).toBe(true)
  stream.connect()
  streams[0].emit(snapshot('11','4'))
  await Promise.resolve()
  expect(read).toHaveBeenCalledTimes(2)
  expect(accepted.at(-1)?.sequence).toBe('9')
  stream.close()
  expect(streams.every(s=>s.signal.aborted)).toBe(true)
})
