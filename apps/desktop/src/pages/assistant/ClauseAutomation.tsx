import {useLayoutEffect,useState,useSyncExternalStore} from 'react'
import {BookOpenCheck} from 'lucide-react'
import {Select} from '../../components/ui/Select'
import {Switch} from '@/preview/ui/switch'
import {Notice} from '../../ui/Controls'
import {bindTurn,getProvider,turnSettings,useSelection} from './provider-state'
import {useCatalog,type External} from './modelCatalog'
import {startClauseScheduler} from './clauseScheduler'
import type {reviewClauses} from './clauseReview'

type Bridge={invoke:<T>(op:string,args:object)=>Promise<T>}
type Grant={provider:External;model:string;budget:number;includeCode?:boolean}
const native=()=> (window as Window&{__TAURI_INTERNALS__?:Bridge}).__TAURI_INTERNALS__
const key='triai.clauses.grant.v1'
const limits=[1,5,10,25,50,100]
function restore():Grant|null{
  try{
    const g=JSON.parse(localStorage.getItem(key)??'null')
    if((g?.provider==='codex'||g?.provider==='claude')&&typeof g.model==='string'&&g.model&&limits.includes(g.budget))
      return {provider:g.provider,model:g.model,budget:g.budget,includeCode:g.includeCode===true}
  }catch{/* No grant without a valid local preference. */}
  return null
}
const listeners=new Set<()=>void>()
let state={grant:restore(),error:''}
function update(grant:Grant|null,error=''){
  state={grant,error}
  for(const listener of listeners)listener()
}
function subscribe(listener:()=>void){listeners.add(listener);return ()=>{listeners.delete(listener)}}
const useGrant=()=>useSyncExternalStore(subscribe,()=>state)
let writes=Promise.resolve()
function configure(bridge:Bridge,grant:Grant|null){
  const operation=writes.then(()=>bridge.invoke<void>('triai_clauses',{
    op:grant?.includeCode?'configure_joint':'configure',provider:grant?.provider??null,model:grant?.model??'',budget:grant?.budget??0
  }))
  writes=operation.catch(()=>{})
  return operation
}
function change(grant:Grant|null){
  const bridge=native()
  if(!bridge)return
  let error=''
  try{
    if(grant)localStorage.setItem(key,JSON.stringify(grant))
    else localStorage.removeItem(key)
  }catch{
    error='未能保存条款核对设置'
    grant=null
  }
  update(grant,error)
  if(!grant)void configure(bridge,null).catch(()=>{
    if(!state.grant)update(null,'已停止核对，未能更新本机授权')
  })
}

function useTarget(){
  const selection=useSelection()
  const catalog=useCatalog()
  const agent=catalog.agents.find(a=>a.id===selection.provider)
  const name=selection.model||agent?.current||''
  const model=agent&&Object.hasOwn(agent.ids,name)?agent.ids[name]:''
  return {agent,name,model,selection}
}

// Keep polling independent of the settings route. A new provider or model
// requires an explicit new grant. Catalog refreshes merely suspend the turn.
function Authorized({grant,bridge}:{grant:Grant;bridge:Bridge}){
  const {agent,model,selection}=useTarget()
  useLayoutEffect(()=>{
    if(grant!==state.grant)return
    if(selection.provider!==grant.provider||agent&&model!==grant.model){
      change(null)
      return
    }
    if(!agent||!model)return
    const {provider,budget}=grant
    let disposed=false,stop:(()=>void)|undefined
    const live=()=>!disposed&&state.grant===grant&&getProvider()===provider
    const report=(error:string)=>{if(live()&&state.error!==error)update(grant,error)}
    void configure(bridge,grant).then(()=>{
      if(!live())return
      report('')
      stop=startClauseScheduler(provider,{
        bind(signal){
          bindTurn(signal,true)
          const turn=turnSettings(signal)
          if(!live()||turn.unavailable||turn.modelId!==model||!turn.readOnly||turn.full)throw Error('STALE')
        },
        async pending(limit){
          if(!live())return []
          const rows=await bridge.invoke<Parameters<typeof reviewClauses>[1]>(
            'triai_clauses',{op:'pending',provider,model,limit})
          return live()?rows:[]
        },
        model,
        async begin(ids){
          if(!live())throw Error('STALE')
          return bridge.invoke<string>('triai_clauses',{op:'begin',provider,model,ids})
        },
        async uncertain(attempt){
          // Cancellation must still retire this exact attempt after revoke.
          await bridge.invoke('triai_clauses',{op:'uncertain',provider,model,attempt})
        },
        async save(_,answers,attempt){
          if(!live()||!attempt)throw Error('STALE')
          await bridge.invoke('triai_clauses',{op:'save',provider,model,attempt,answers})
          report('')
        },
      },budget,report)
    }).catch(()=>report('无法启用条款核对，请重新授权'))
    return ()=>{disposed=true;stop?.()}
  },[agent,model,selection.provider,bridge,grant])
  return null
}
export function ClauseAutomation(){
  const {grant}=useGrant()
  const bridge=native()
  return grant&&bridge?<Authorized grant={grant} bridge={bridge}/>:null
}

export function ClausePreference(){
  return native()?<Controls/>:null
}
function Controls(){
  const {agent,model,name}=useTarget()
  const {grant,error}=useGrant()
  const [limit,setLimit]=useState(grant?.budget??10)
  return <section className="aux-card">
    <h2><BookOpenCheck aria-hidden/>文档条款</h2>
    <div className="preferences-row">
      <span>自动核对条款<small>{agent&&model?(grant&&!grant.includeCode?'仅发送已授权文档片段，重新开启后也核对源码 · ':'将已授权的文档与源码片段发送给 ')+agent.name+' · '+name:'请先在对话中选择可用的本地 Agent 和模型'}</small></span>
      <Switch aria-label="自动核对条款" checked={!!grant} disabled={!grant&&!model}
        onCheckedChange={enabled=>change(enabled&&agent&&model?{provider:agent.id,model,budget:limit,includeCode:true}:null)}/>
    </div>
    <div className="preferences-row"><span>每日调用上限</span>
      <Select aria-label="每日调用上限" value={grant?.budget??limit} onValueChange={value=>{
        setLimit(Number(value))
        if(grant)change({...grant,budget:Number(value)})
      }}>{limits.map(n=><Select.Option key={n} value={n}>{n} 次</Select.Option>)}</Select>
    </div>
    {error&&<Notice tone="error">{error}</Notice>}
  </section>
}
