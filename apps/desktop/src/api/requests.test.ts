import {expect,test,vi} from 'vitest'
import {createRequests,type PageLoader} from './requests'
import {ServiceError} from './contracts'

const page=(items:string[],next_cursor:string|null=null)=>({items,next_cursor,coverage:'complete' as const})
const identify=(id:string)=>id

test('cancels late attempts, suppresses double loads and preserves row identity across pages',async()=>{
  let finish!:(result:ReturnType<typeof page>)=>void
  const delay=new Promise<ReturnType<typeof page>>(resolve=>{finish=resolve})
  const load=vi.fn<PageLoader<string>>().mockReturnValueOnce(delay)
    .mockResolvedValueOnce(page(['a','b'],'next')).mockResolvedValueOnce(page(['b','c']))
  const query=createRequests('workspace@release:target',load,identify)
  const late=query.more()
  await query.more()
  expect(load).toHaveBeenCalledOnce()
  query.cancel()
  expect(load.mock.calls[0][1].aborted).toBe(true)
  await query.more()
  await query.more()
  finish(page(['wrong']))
  await late
  expect(query.snapshot()).toMatchObject({rows:['a','b','c'],cursor:null,requestId:'3'})
  expect(load.mock.calls.map(([cursor,,id])=>[cursor,id])).toEqual([[undefined,'1'],[undefined,'2'],['next','3']])
})

test('disconnect resumes the same cursor, a loop requires restart, permission loss clears sensitive rows',async()=>{
  const load=vi.fn<PageLoader<string>>()
    .mockResolvedValueOnce(page(['a'],'x'))
    .mockRejectedValueOnce(new ServiceError('UNAVAILABLE'))
    .mockResolvedValueOnce(page(['wrong'],'x'))
    .mockResolvedValueOnce(page(['fresh'],'b'))
    .mockRejectedValueOnce(new ServiceError('FORBIDDEN'))
  const query=createRequests('w@old',load,identify)
  await query.more()
  await query.more()
  expect(query.snapshot()).toMatchObject({failure:'UNAVAILABLE',cursor:'x',rows:['a']})
  await query.more()
  expect(query.snapshot()).toMatchObject({failure:'BAD_CURSOR',rows:['a']})
  await query.more()
  expect(query.snapshot()).toMatchObject({rows:['fresh']})
  await query.more()
  await query.more()
  expect(query.snapshot()).toMatchObject({rows:[],failure:'FORBIDDEN'})
  expect(load.mock.calls.map(([cursor])=>cursor)).toEqual([undefined,'x','x',undefined,'b'])
})
