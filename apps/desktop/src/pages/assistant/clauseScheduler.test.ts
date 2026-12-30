// @vitest-environment jsdom
import {afterEach,beforeEach,expect,test,vi} from 'vitest'
import {reviewClauses} from './clauseReview'
import {startClauseScheduler} from './clauseScheduler'

vi.mock('./clauseReview',()=>({reviewClauses:vi.fn()}))
const review=vi.mocked(reviewClauses)
const task=(id:string)=>({input:id.repeat(64),rule:'s14.clause-subject/2',
  focus:{path:'chapter.md',line:1,name:'Example',kind:'text'},choices:[],definitions:[]})
const a=task('a'),b=task('b')
const port={pending:vi.fn<Parameters<typeof startClauseScheduler>[1]['pending']>(),
  save:vi.fn<Parameters<typeof startClauseScheduler>[1]['save']>()}
const error=vi.fn()
const stops:(()=>void)[]=[]
const start=(budget=2,provider:'codex'|'claude'='codex')=>{
  const stop=startClauseScheduler(provider,port,budget,error)
  stops.push(stop)
  return stop
}
const wait=(ms:number)=>vi.advanceTimersByTimeAsync(ms)

beforeEach(()=>{
  vi.useFakeTimers()
  vi.setSystemTime(new Date(2026,5,10,12))
  localStorage.clear()
  vi.resetAllMocks()
  port.pending.mockResolvedValue([a,a])
  port.save.mockResolvedValue(undefined)
  review.mockImplementation(async(_,tasks)=>Object.fromEntries(tasks.map(t=>[t.input,null])))
})
afterEach(()=>{
  for(const stop of stops.splice(0))stop()
  vi.useRealTimers()
  localStorage.clear()
})

test('an empty or invalid allowance never starts discovery',async()=>{
  start(0);start(NaN);start(-1)
  await wait(100_000)
  expect(port.pending).not.toHaveBeenCalled()
})
test('deduplicates inputs, including abstentions, and discovers later additions',async()=>{
  start()
  await wait(3000)
  expect(review).toHaveBeenCalledTimes(1)
  expect(review.mock.calls[0][1]).toEqual([a])
  port.pending.mockResolvedValue([a,b])
  await wait(60_000)
  expect(port.save).toHaveBeenLastCalledWith('codex',{[b.input]:null})
})
test('daily call allowance survives a restart and provider change, resets at local midnight',async()=>{
  vi.setSystemTime(new Date(2026,5,10,23,59,30))
  const stop=start(1)
  await wait(1)
  stop()
  start(1,'claude')
  await wait(10)
  expect(review).toHaveBeenCalledTimes(1)
  await wait(60_000)
  expect(review).toHaveBeenCalledTimes(2)
  expect(review.mock.calls[1][0]).toBe('claude')
})
test('aborting during discovery prevents any model call',async()=>{
  let release!:()=>void
  port.pending.mockImplementation(()=>new Promise(resolve=>{release=()=>resolve([a])}))
  const stop=start()
  await wait(1)
  stop();release()
  await wait(60_000)
  expect(review).not.toHaveBeenCalled()
})
test('cancellation aborts the active turn and discards late output',async()=>{
  let release!:()=>void
  review.mockImplementation(()=>new Promise(resolve=>{release=()=>resolve({[a.input]:null})}))
  const stop=start()
  await wait(10_000)
  stop();release()
  await wait(60_000)
  expect(review.mock.calls[0][2].aborted).toBe(true)
  expect(port.save).not.toHaveBeenCalled()
  expect(error).not.toHaveBeenCalled()
})
test('backs off on errors without leaking model output or exceeding the allowance',async()=>{
  review.mockRejectedValue(Error('private text'))
  start()
  await wait(14_999)
  expect(review).toHaveBeenCalledTimes(1)
  expect(error.mock.calls[0][0]).not.toContain('private text')
  await wait(120_000)
  expect(review).toHaveBeenCalledTimes(2)
})
test('failed saves retry without spending another turn, subject to renewed grants',async()=>{
  port.save.mockRejectedValueOnce(Error())
  start(1)
  await wait(15_001)
  expect(review).toHaveBeenCalledTimes(1)
  expect(port.save).toHaveBeenCalledTimes(2)
})
test('a revoked task is never included in a retried write',async()=>{
  port.save.mockRejectedValueOnce(Error())
  start(1)
  await wait(1)
  port.pending.mockResolvedValue([])
  await wait(15_001)
  expect(port.save).toHaveBeenCalledTimes(1)
})

function durable(){
  const begin=vi.fn(async(_ids:string[])=>'lease')
  const uncertain=vi.fn(async(_attempt:string)=>{})
  function run(model='local'){
    const stop=startClauseScheduler('codex',{...port,model,begin,uncertain},1,error)
    stops.push(stop)
    return stop
  }
  return {begin,uncertain,run}
}

test('an unsuccessful begin never invokes a model or charges its daily budget',async()=>{
  const {begin,run}=durable()
  begin.mockRejectedValueOnce(Error())
  run()
  await wait(100)
  expect(review).not.toHaveBeenCalled()
  expect(localStorage.length).toBe(0)
  await wait(15_000)
  expect(begin).toHaveBeenCalledWith([a.input])
  expect(port.save).toHaveBeenCalledWith('codex',{[a.input]:null},'lease')
})
test('frozen response survives restart, missing pending rows and exhausted budget',async()=>{
  const {begin,run,uncertain}=durable()
  port.save.mockRejectedValueOnce(Error())
  const stop=run()
  await wait(1)
  stop()
  port.pending.mockResolvedValue([])
  const other=run('other-model')
  await wait(1)
  other()
  expect(port.save).toHaveBeenCalledTimes(1)
  run()
  await wait(1)
  expect(port.save.mock.calls).toEqual([
    ['codex',{[a.input]:null},'lease'],['codex',{[a.input]:null},'lease']
  ])
  expect(begin).toHaveBeenCalledTimes(1)
  expect(review).toHaveBeenCalledTimes(1)
  expect(uncertain).not.toHaveBeenCalled()
  expect(JSON.stringify(localStorage)).not.toContain('chapter.md')
})
test('late results following cancellation retire the original attempt without saving',async()=>{
  const {run,uncertain}=durable()
  let release!:()=>void
  review.mockImplementation(()=>new Promise(resolve=>{release=()=>resolve({[a.input]:null})}))
  const stop=run()
  await wait(1)
  stop()
  await wait(1)
  expect(uncertain).toHaveBeenCalledWith('lease')
  release()
  await wait(1)
  expect(port.save).not.toHaveBeenCalled()
  expect(uncertain).toHaveBeenCalledTimes(1)
})
test('a lost uncertainty acknowledgement retries retirement rather than the model',async()=>{
  const {run,uncertain}=durable()
  uncertain.mockRejectedValueOnce(Error())
  review.mockRejectedValueOnce(Error())
  const stop=run()
  await wait(1)
  stop()
  run()
  await wait(30_000)
  expect(uncertain.mock.calls).toEqual([['lease'],['lease']])
  expect(port.save).not.toHaveBeenCalled()
  expect(review).toHaveBeenCalledTimes(1)
})
