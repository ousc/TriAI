import {reviewClauses} from './clauseReview'

type Provider='codex'|'claude'
type Answers=Record<string,number|null>
type Receipt={attempt:string;ids:string[];answers?:Answers}
type Port={
  model?:string
  begin?:(ids:string[])=>Promise<string>
  uncertain?:(attempt:string)=>Promise<void>
  bind?:(signal:AbortSignal)=>void
  pending:(limit:number)=>Promise<Parameters<typeof reviewClauses>[1]>
  save:(provider:Provider,answers:Answers,attempt?:string)=>Promise<void>
}

const key='triai.clauses.daily.v1'
const batch=6
const idle=3_000
const busy=2_000
const today=()=>{
  const date=new Date()
  return [date.getFullYear(),date.getMonth()+1,date.getDate()].join('-')
}

// One budget for both local agents. Reserve before dispatch, including turns
// cancelled after dispatch. The counter contains no task data.
function used(day:string){
  const raw=localStorage.getItem(key)
  if(raw===null)return 0
  const entry=JSON.parse(raw)
  if(typeof entry?.day!=='string'||!Number.isSafeInteger(entry.used)||entry.used<0)
    throw Error('Invalid usage counter')
  return entry.day===day?entry.used:0
}

// Serialize overlapping mounts even in WebViews without Web Locks. The host
// supplies only authorized tasks and checks their immutable input IDs on save.
let active=false
export function startClauseScheduler(provider:Provider,port:Port,budget:number,onError:(message:string)=>void):()=>void{
  if(!Number.isSafeInteger(budget)||budget<=0)return ()=>{}
  const controller=new AbortController()
  const {signal}=controller
  const saved=new Set<string>()
  const unsaved=new Map<string,number|null>()
  let timer:ReturnType<typeof setTimeout>
  // Only opaque IDs and finite answer indices leave memory. A crash before
  // freezing means unknown outcome. After freezing, only retry the same save.
  const journal='triai.clauses.attempt.v1:'+JSON.stringify([provider,port.model??''])
  function freeze(receipt:Receipt){
    localStorage.setItem(journal,JSON.stringify(receipt))
  }
  function validate(receipt:Receipt){
    const {attempt,ids,answers}=receipt
    if(typeof attempt!=='string'||!attempt.trim()||attempt.length>256||
      !Array.isArray(ids)||!ids.length||ids.length>batch||new Set(ids).size!==ids.length||
      !ids.every(id=>typeof id==='string'&&/^[0-9a-f]{64}$/.test(id))||
      (answers!==undefined&&(!answers||typeof answers!=='object'||Array.isArray(answers)||
        Object.keys(answers).length!==ids.length||!ids.every(id=>{
          const n=answers[id]
          return n===null||Number.isSafeInteger(n)&&n>=0
        }))))throw Error('Invalid attempt')
    return receipt
  }
  async function settle(receipt:Receipt){
    const {attempt,ids,answers}=validate(receipt)
    for(const id of ids)saved.add(id)
    if(answers){
      phase='条款核对结果保存失败'
      await port.save(provider,answers,attempt)
    }else{
      phase='条款核对中断，未能记录状态'
      if(!port.uncertain)throw Error('Missing attempt handler')
      await port.uncertain(attempt)
    }
    localStorage.removeItem(journal)
  }
  let failures=0
  let phase=''
  async function processBatch(){
    if(signal.aborted)return idle
    if(port.begin){
      phase='无法恢复上次条款核对'
      const raw=localStorage.getItem(journal)
      if(raw!==null){
        await settle(JSON.parse(raw))
        return busy
      }
    }
    phase='无法读取今日核对次数'
    if(!unsaved.size&&used(today())>=budget)return idle
    phase='无法读取待核对条款'
    const pending=await port.pending(batch)
    if(signal.aborted)return idle
    const unique=new Map(pending.filter(t=>!saved.has(t.input)).map(t=>[t.input,t]))
    const tasks=[...unique.values()].slice(0,batch)
    // Recheck the current grant before retrying a write. Never resubmit a
    // completed prompt solely because the host could not persist its answer.
    for(const id of unsaved.keys())if(!unique.has(id))unsaved.delete(id)
    if(!tasks.length)return idle
    if(port.begin){
      const ids=tasks.map(t=>t.input)
      phase='无法登记条款核对'
      port.bind?.(signal)
      const receipt=validate({attempt:await port.begin(ids),ids})
      let frozen:Receipt
      try{
        freeze(receipt)
        signal.throwIfAborted()
        port.bind?.(signal)
        const day=today(),count=used(day)
        if(count>=budget)throw Error('Budget exhausted')
        localStorage.setItem(key,JSON.stringify({day,used:count+1}))
        phase='本地 Agent 未完成条款核对'
        // Retirement must not wait for an adapter hung during cancellation.
        let abort!:()=>void
        const cancelled=new Promise<never>((_,reject)=>{
          abort=()=>reject(signal.reason)
          signal.addEventListener('abort',abort,{once:true})
        })
        const answers=await Promise.race([reviewClauses(provider,tasks,signal),cancelled])
          .finally(()=>signal.removeEventListener('abort',abort))
        signal.throwIfAborted()
        frozen=validate({...receipt,answers})
        freeze(frozen)
      }catch(e){
        const reason=phase
        await settle(receipt)
        phase=reason
        throw e
      }
      await settle(frozen)
      return busy
    }
    if(!unsaved.size){
      phase='无法记录今日核对次数'
      const day=today(),count=used(day)
      if(count>=budget)return idle
      port.bind?.(signal)
      localStorage.setItem(key,JSON.stringify({day,used:count+1}))
      phase='本地 Agent 未完成条款核对'
      const answers=await reviewClauses(provider,tasks,signal)
      if(signal.aborted)return idle
      for(const [id,value] of Object.entries(answers))unsaved.set(id,value)
    }
    phase='条款核对结果保存失败'
    await port.save(provider,Object.fromEntries(unsaved))
    for(const id of unsaved.keys())saved.add(id)
    unsaved.clear()
    return busy
  }
  async function tick(){
    if(signal.aborted)return
    let delay=busy
    if(!active){
      active=true
      try{
        phase='暂时无法启动条款核对'
        const locks=globalThis.navigator?.locks
        delay=locks?await locks.request(key,{ifAvailable:true},lock=>lock?processBatch():busy):await processBatch()
        failures=0
      }catch{
        if(signal.aborted)return
        delay=Math.min(600_000,15_000*2**Math.min(failures++,6))
        onError(phase+'，稍后自动重试')
      }finally{active=false}
    }
    if(!signal.aborted)timer=setTimeout(tick,delay)
  }
  timer=setTimeout(tick,0)
  return ()=>{clearTimeout(timer);controller.abort();unsaved.clear();saved.clear()}
}
