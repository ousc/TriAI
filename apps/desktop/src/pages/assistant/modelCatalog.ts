import {workspaceBrowser} from '@/api/workspaceBrowser'
import {useEffect,useSyncExternalStore} from 'react'
import {acp} from './acp'

export type External='codex'|'claude'
export type AgentCatalog={
 id:External;name:string;enabled:boolean;current:string;captured:number;models:string[]
 ids:Record<string,string>;defaults:Record<string,string>;reasoning:Record<string,string[]>;levels:Record<string,Record<string,string>>
}
export type Config={id:string;category:string;currentValue:string;options:{value:string;name:string}[]}
export function option(data:Record<string,unknown>,category:string):Config|undefined{
 const opts=data.configOptions
 // The native bridge projects only select controls from this session.
 if(Array.isArray(opts)){
  const found=opts.find(x=>x?.category===category&&typeof x.id==='string'&&Array.isArray(x.options))
  if(found)return found
 }
}
function extract(id:External,data:Record<string,unknown>):AgentCatalog{
 const models=option(data,'model')
 const legacy=data.models as {availableModels?:{modelId:string;name:string}[];currentModelId?:string}|undefined
 const actual=models?.currentValue??legacy?.currentModelId
 const choices=models?.options??legacy?.availableModels?.map(m=>({value:m.modelId,name:m.name}))??[]
 const names=new Map<string,string>()
 for(const m of choices){
  if(typeof m.value!=='string'||!m.value||typeof m.name!=='string')continue
  const label=m.name.trim()||m.value
  names.set(names.has(label)?label+' · '+m.value:label,m.value)
 }
 return {id,name:id==='codex'?'Codex':'Claude Code',enabled:true,captured:Date.now(),models:[...names.keys()],
   current:[...names].find(([,value])=>value===actual)?.[0]??'',ids:Object.fromEntries(names),
   defaults:Object.create(null),reasoning:Object.create(null),levels:Object.create(null)}
}
function efforts(p:AgentCatalog,name:string,data:Record<string,unknown>){
 const opt=option(data,'thought_level')
 p.levels[name]=Object.fromEntries(opt?.options.map(m=>[m.value,m.name])??[])
 p.defaults[name]=opt?.currentValue??''
 p.reasoning[name]=Object.keys(p.levels[name])
}
export type CatalogStatus='checking'|'available'|'disconnected'|'login'|'failed'
type State={agents:AgentCatalog[];loading:boolean;errors:string[];status:Record<External,CatalogStatus>}
const providers=['codex','claude'] as const
let catalog:State={agents:[],loading:false,errors:[],status:{codex:'disconnected',claude:'disconnected'}}
const started=new Set<External>()
const pending=new Map<External,Promise<void>>()
const listeners=new Set<()=>void>()
function publish(id:External,next:CatalogStatus,entry?:AgentCatalog){
 const status={...catalog.status,[id]:next}
 const agents=providers.flatMap(key=>key===id?(entry?[entry]:[]):catalog.agents.filter(a=>a.id===key))
 const errors=providers.filter(key=>started.has(key)&&status[key]!=='available'&&status[key]!=='checking')
 catalog={agents,status,errors,loading:providers.some(key=>status[key]==='checking')}
 for(const cb of listeners)cb()
}
function subscribe(cb:()=>void){listeners.add(cb);return ()=>{listeners.delete(cb)}}
export const agents=()=>catalog.agents
export function useCatalog(){
 useEffect(()=>{if(started.size<providers.length)void refreshMissing()},[])
 return useSyncExternalStore(subscribe,()=>catalog)
}
function initial(id:External,data:Record<string,unknown>){
 const entry=extract(id,data)
 if(!entry.models.length)throw Error('NO_MODELS')
 if(entry.current)efforts(entry,entry.current,data)
 return entry
}
async function browserCatalog(id:External){
 if(!workspaceBrowser)throw Error('MISSING_TOOL')
 const response=await fetch('/__triai/models',{method:'POST',headers:{'Content-Type':'application/json','x-triai-dev':'1'},
   body:JSON.stringify({provider:id}),signal:AbortSignal.timeout(40000)})
 const {result,error}=await response.json()
 if(error||!response.ok)throw Error(error||'UNAVAILABLE')
 const entry=initial(id,result.initial)
 for(const state of result.states??[]){
  const value=option(state,'model')?.currentValue
  const name=entry.models.find(m=>entry.ids[m]===value)
  if(name)efforts(entry,name,state)
 }
 return entry
}
async function nativeCatalog(id:External,detected:Promise<Record<External,boolean>>){
 const available=(await detected)?.[id]
 if(available===false)throw Error('MISSING_TOOL')
 if(available!==true)throw Error('UNAVAILABLE')
 const controller=new AbortController()
 const timer=setTimeout(()=>controller.abort(),40000)
 let result:AgentCatalog|undefined
 try{
  await acp(id,{signal:controller.signal,approvalSignal:controller.signal,prompt:'',skillText:'',history:[],
    desktop:async()=>{},onText:()=>{},onTool:()=>{},probe:async(data,select)=>{
     const entry=initial(id,data)
     const model=option(data,'model')
     // These controls depend on the model in this temporary ACP session.
     if(model&&entry.current){
      try{
       for(const name of entry.models){
        if(name===entry.current)continue
        const state=await select(model.id,entry.ids[name])
        if(option(state,'model')?.currentValue===entry.ids[name])efforts(entry,name,state)
       }
      }finally{if(!controller.signal.aborted)await select(model.id,model.currentValue)}
     }
     result=entry
    }})
  if(!result||controller.signal.aborted)throw Error('UNAVAILABLE')
  return result
 }finally{clearTimeout(timer)}
}
function refreshMissing(){
 return inspect(providers.filter(id=>!started.has(id)))
}
export function refreshCatalog(id?:External){
 return inspect(id?[id]:providers)
}
async function inspect(ids:readonly External[]){
 const native=(window as Window & {__TAURI_INTERNALS__?:{invoke:(op:string,input:object)=>Promise<Record<External,boolean>>}}).__TAURI_INTERNALS__
 let detection:Promise<Record<External,boolean>>|undefined
 await Promise.all(ids.map(id=>{
  const active=pending.get(id)
  if(active)return active
  started.add(id)
  const task=Promise.resolve().then(async()=>{
   try{
    const entry=native?await nativeCatalog(id,detection??=native.invoke('triai_acp',{op:'detect',id:'detect',params:{}}))
      :await browserCatalog(id)
    publish(id,'available',entry)
   }catch(error){
    const code=error instanceof Error?error.message:error
    publish(id,code==='AUTH_REQUIRED'?'login':code==='MISSING_TOOL'?'disconnected':'failed')
   }finally{pending.delete(id)}
  })
  pending.set(id,task)
  publish(id,'checking')
  return task
 }))
}
