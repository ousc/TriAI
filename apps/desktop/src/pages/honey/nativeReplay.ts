import {nativeBridge} from '../../api/native'
import type {Binding,ReplayHost,Report} from './ReplayPanel'

type Mode='export'|'replay'
type Files={
  workspace:string;generation:string;release:string;honey_id:string;grant:AbortSignal
  export:boolean;replay:boolean
  run:(id:string,op:Mode,binding:Binding)=>Promise<unknown>
  progress:(id:string)=>Promise<unknown>
  cancel:(id:string)=>Promise<unknown>
}
const files=()=>(window as Window&{triAIHoney?:Files}).triAIHoney
function count(n:unknown):n is number{
  return typeof n==='number'&&Number.isSafeInteger(n)&&n>=0&&n<=512
}
function decode(value:unknown,id:string):Report{
  if(!value||typeof value!=='object')throw Error()
  const result=value as Record<string,unknown>
  if(result.id!==id||!result.binding||typeof result.binding!=='object'||!count(result.blocks)||
      !['complete','corrupt','missing'].includes(String(result.integrity))||
      !Array.isArray(result.tables)||!result.tables.every(x=>typeof x==='string'&&x.trim())||
      !Array.isArray(result.differences)||!result.differences.every(x=>typeof x==='string'&&x.trim())||
      typeof result.comparedToRelease!=='boolean'||
      result.recomputed!==null&&typeof result.recomputed!=='boolean')throw Error()
  return {...result.binding as Binding,blocks:result.blocks,integrity:result.integrity as Report['integrity'],
    tables:result.tables,differences:result.differences,comparedToRelease:result.comparedToRelease,
    recomputed:result.recomputed??undefined}
}

export function nativeReplay(subject:Binding):ReplayHost|undefined{
  const port=files(),reader=nativeBridge()
  if(!port||!reader||port.grant?.aborted!==false||reader.generation!==port.generation||
    reader.workspace!==port.workspace||port.workspace!==subject.workspace||port.release!==subject.release||
    port.honey_id!==subject.honey_id||!port.export&&!port.replay)return
  function bind(op:Mode,bridge:Files):NonNullable<ReplayHost[Mode]>{
    return async(binding,part,signal)=>{
      const id=Array.from(crypto.getRandomValues(new Uint8Array(32)),n=>n.toString(16).padStart(2,'0')).join('')
      const current=()=>!signal.aborted&&!bridge.grant.aborted&&bridge===files()&&nativeBridge()===reader
      if(!current())throw Error('FORBIDDEN')
      let closed=false,blocks=0,timer:ReturnType<typeof setTimeout>|undefined
      const update=(n:number)=>{while(blocks<n)part(blocks++)}
      const cancel=()=>{
        closed=true
        clearTimeout(timer)
        void bridge.cancel(id).catch(()=>{})
      }
      async function progress(){
        if(closed||!current())return
        try{
          const n=await bridge.progress(id)
          if(closed||!current())return
          if(count(n))update(n)
          timer=setTimeout(progress,120)
        }catch{/* The final authenticated response owns the outcome. */}
      }
      signal.addEventListener('abort',cancel,{once:true})
      try{
        timer=setTimeout(progress,120)
        const reply=await bridge.run(id,op,binding)
        if(!current())throw Error('FORBIDDEN')
        const report=decode(reply,id)
        if(blocks>report.blocks)throw Error('INCOMPLETE')
        update(report.blocks)
        return report
      }finally{
        closed=true
        clearTimeout(timer)
        signal.removeEventListener('abort',cancel)
      }
    }
  }
  return {grant:port.grant,
    ...(port.export?{export:bind('export',port)}:{}),
    ...(port.replay?{replay:bind('replay',port)}:{})}
}
