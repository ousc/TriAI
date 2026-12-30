import {randomUUID} from 'node:crypto'
import {AsyncLocalStorage} from 'node:async_hooks'

const context=new AsyncLocalStorage()
const controls=new WeakMap()
export function taskSignal(){return context.getStore()?.signal}
export function startTask(row){
 const control=new AbortController()
 controls.set(row,control)
 Object.assign(row,{id:randomUUID(),status:'running',step:'排队中',steps:['排队中'],cancellable:true})
 delete row.error
 return async work=>{
  if(controls.get(row)!==control)return
  const progress=step=>{
   control.signal.throwIfAborted()
   if(step==='保存索引')row.cancellable=false
   if(row.step.split(' · ')[0]===step.split(' · ')[0])row.steps[row.steps.length-1]=step
   else row.steps.push(step)
   row.step=step
  }
  try{
   control.signal.throwIfAborted()
   await context.run(control,()=>work(progress))
  }catch(e){
   if(!control.signal.aborted)throw e
   Object.assign(row,{status:'cancelled',step:'已取消'})
  }finally{controls.delete(row);row.cancellable=false}
 }
}
export function cancelTask(row){
 const control=controls.get(row)
 if(!control||!row.cancellable)throw Error('STALE')
 row.cancellable=false
 if(row.step==='排队中'){
  controls.delete(row)
  Object.assign(row,{status:'cancelled',step:'已取消'})
 }else row.step='正在取消'
 control.abort()
}
