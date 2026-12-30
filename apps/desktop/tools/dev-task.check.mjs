import {test} from 'node:test'
import assert from 'node:assert/strict'
import {indexJobs} from './dev-source.mjs'
import {startTask,cancelTask,taskSignal} from './dev-task.mjs'

test('a queued job can be cancelled immediately and stale actions cannot affect its retry',async()=>{
 const name='repo',branch='main',add=[{name,branch}]
 const session={local:new Map([[name,{item:{name,branches:[{name:branch,commit:'a'.repeat(40)}]}}]]),queue:new Promise(()=>{})}
 const [{id}]=await indexJobs(session,{add})
 assert.equal((await indexJobs(session,{action:'cancel',id}))[0].status,'cancelled')
 const [next]=await indexJobs(session,{action:'retry',id})
 assert.notEqual(id,next.id)
 await assert.rejects(indexJobs(session,{action:'cancel',id}),/STALE/)
 assert.equal(next.status,'running')
})

test('cancel interrupts work and the final write is protected',async()=>{
 const row={}
 await startTask(row)(async progress=>{
  progress('正在建立索引 · 1/3')
  progress('正在建立索引 · 2/3')
  cancelTask(row)
  taskSignal().throwIfAborted()
  assert.fail()
 })
 assert.equal(row.status,'cancelled')
 assert.deepEqual(row.steps,['排队中','正在建立索引 · 2/3'])
 await startTask(row)(async progress=>{
  progress('保存索引')
  assert.throws(()=>cancelTask(row),/STALE/)
  assert.equal(taskSignal().aborted,false)
 })
})
