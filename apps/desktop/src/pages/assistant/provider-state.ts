import {useSyncExternalStore} from 'react'
import type {Provider as Endpoint} from './Providers'
import {localModel} from './model'
import {agents,type External} from './modelCatalog'
export type Provider='builtin'|External
const catalogKey='triai.api.providers.v1'
const preferenceKey='triai.assistant.selection.v2'
type Selection={provider:string;model:string;effort:string}
function initialSelection():Selection{
 try{
  const v=JSON.parse(localStorage.getItem(preferenceKey)??'null')
  if(v&&['provider','model','effort'].every(k=>typeof v[k]==='string'))return v
  const provider=localStorage.getItem('triai.assistant.provider.v1')
  if(provider==='codex'||provider==='claude')return {provider,model:'',effort:''}
 }catch{/* Storage is optional. */}
 return {provider:localModel()?'builtin':'codex',model:'',effort:''}
}
type Saved=Endpoint&{needsKey?:boolean}
function initialApis():Saved[]{
 try{
  const value=JSON.parse(localStorage.getItem(catalogKey)??'[]')
  if(Array.isArray(value))return value.filter(v=>typeof v?.id==='string'&&!['codex','claude','builtin'].includes(v.id)&&
    typeof v.name==='string'&&typeof v.baseUrl==='string'&&Array.isArray(v.models)&&v.models.every((m:unknown)=>typeof m==='string')&&
    typeof v.enabled==='boolean'&&v.reasoning&&typeof v.reasoning==='object').map(v=>({...v,key:''}))
 }catch{/* Never expose a storage error in a model prompt. */}
 return []
}
let selected=initialSelection(),apis=initialApis(),generation=0,access='每次询问'
const listeners=new Set<()=>void>()
function subscribe(listener:()=>void){listeners.add(listener);return ()=>{listeners.delete(listener)}}
function notify(){listeners.forEach(l=>l())}
export function useApiProviders(){return useSyncExternalStore(subscribe,()=>apis)}
export function saveApis(change:React.SetStateAction<Endpoint[]>){
 const next=typeof change==='function'?change(apis):change
 const previous=apis.find(a=>a.id===selected.provider)
 const current=next.find(a=>a.id===selected.provider)
 const metadata=next.map(({key,...rest})=>({...rest,needsKey:!!key||(!key&&!!(rest as Saved).needsKey)}))
 localStorage.setItem(catalogKey,JSON.stringify(metadata))
 if(current!==previous){generation++;access='每次询问'}
 apis=next
 notify()
}
export const getProvider=():Provider=>selected.provider==='codex'||selected.provider==='claude'?selected.provider:'builtin'
export const useSelection=()=>useSyncExternalStore(subscribe,()=>selected)
export const useAccess=()=>useSyncExternalStore(subscribe,()=>access)
export function setTrust(value:string){access=value;notify()}
export function resetTrust(){setTrust('每次询问')}
export function useModelKey(){return useSyncExternalStore(subscribe,()=>JSON.stringify([selected.provider,selected.model,generation]))}
export function choose(next:Selection){
 const initial=agents().find(a=>a.id===selected.provider)?.current
 if(next.provider===selected.provider&&!selected.model&&initial===next.model)next={...next,model:''}
 if(next.provider!==selected.provider||next.model!==selected.model)access='每次询问'
 selected=next
 try{localStorage.setItem(preferenceKey,JSON.stringify(next))}catch{/* Session only. */}
 notify()
}
export type TurnSettings={modelId?:string;api?:Endpoint;effort:string;full:boolean;readOnly:boolean;unavailable?:boolean}
const requests=new WeakMap<AbortSignal,TurnSettings>()
export function bindTurn(signal:AbortSignal,compact:boolean){
 const agent=agents().find(a=>a.id===selected.provider)
 const api=apis.find(a=>a.id===selected.provider&&a.enabled&&a.models.includes(selected.model))
 const model=selected.model||agent?.current
 const settings:TurnSettings={
  full:!compact&&access==='完全信任',readOnly:compact||access==='只读',
  effort:model&&(agent??api)?.reasoning[model]?.includes(selected.effort)?selected.effort:'',
  api,modelId:api?selected.model:agent&&model?agent.ids[model]:undefined,
  unavailable:selected.provider!=='builtin'&&!api&&(!agent||!model||!Object.hasOwn(agent.ids,model)),
 }
 if(api?.needsKey&&!api.key)settings.unavailable=true
 requests.set(signal,settings)
}
export function turnSettings(signal:AbortSignal):TurnSettings{
 return requests.get(signal)??{effort:'',full:false,readOnly:false}
}
export function localOption(){
 const local=localModel()
 return local?[{id:'builtin',name:'本机模型',models:[local.model],enabled:true}]:[]
}
