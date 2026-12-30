import { useEffect, useSyncExternalStore } from 'react'
import {ModelChoice} from './ModelChoice'
import {Trust} from '../settings/Trust'
import {useCatalog} from './modelCatalog'
import {choose,useSelection,useAccess,setTrust,resetTrust,useApiProviders,bindTurn,getProvider,localOption,type Provider} from './provider-state'
export {getProvider,useModelKey,resetTrust,turnSettings,type Provider} from './provider-state'
import { Approval } from './Approval'

type External = 'codex' | 'claude'

const providers = {builtin:{name:'TriAI'},codex:{name:'Codex'},claude:{name:'Claude Code'}}
export const providerName = (provider: Provider) => providers[provider].name
const running = new Set<AbortSignal>()
const listeners = new Set<() => void>()
const notify = () => listeners.forEach(listener => listener())
function subscribe(listener: () => void) {
  listeners.add(listener)
  return () => { listeners.delete(listener) }
}

export function useProvider() { return useSyncExternalStore(subscribe, getProvider) }

// A provider change remounts both clients. Block it until every live request
// finishes, including the compact chat in the foreground.
export function beginRequest(provider: Provider, signal: AbortSignal, compact=false) {
  if (provider !== getProvider() || signal.aborted) return
  bindTurn(signal,compact)
  running.add(signal)
  const end = () => {
    signal.removeEventListener('abort', end)
    if (!running.delete(signal)) return
    if (pending?.signal === signal) pending.finish(false)
    notify()
  }
  signal.addEventListener('abort', end, { once: true })
  notify()
  return end
}

type Permission = {
  provider: External
  title: string
  signal: AbortSignal
  finish: (allow: boolean) => void
}
let pending: Permission | undefined
export function approve(provider: External, title: string, signal: AbortSignal): Promise<boolean> {
  if (!running.has(signal) || signal.aborted || provider !== getProvider() || pending || !title.trim()) {
    return Promise.resolve(false)
  }
  return new Promise(resolve => {
    const request: Permission = {
      provider, title, signal,
      finish(allow) {
        if (pending !== request) return
        pending = undefined
        resolve(allow && !signal.aborted && running.has(signal) && getProvider() === provider)
        notify()
      },
    }
    pending = request
    notify()
  })
}

export function PermissionDialog({ active }: { active: { current: AbortController | null } }) {
  const request = useSyncExternalStore(subscribe, () => pending)
  if (!request || request.signal !== active.current?.signal) return null
  return <Approval id="acp" title={providerName(request.provider) + ' 工具授权'}
    detail={request.title} finish={request.finish}/>
}

function manageModels(){
 try{sessionStorage.setItem('triai:settings-select','models')}catch{/* Session storage may be disabled. */}
 window.dispatchEvent(new CustomEvent('triai:startup-page',{detail:'settings'}))
 window.dispatchEvent(new CustomEvent('triai:settings-select',{detail:'models'}))
}
export function ProviderPicker({provider,compact=false,manage=manageModels}:{provider:Provider;compact?:boolean;manage?:()=>void}){
 const busy=useSyncExternalStore(subscribe,()=>!!running.size)
 const selected=useSelection()
 const {agents,loading}=useCatalog()
 const apis=useApiProviders()
 useSyncExternalStore(cb=>{window.addEventListener('triai:local-model',cb);return ()=>window.removeEventListener('triai:local-model',cb)},()=>localOption()[0]?.models[0]??'')
 const local=localOption()
 const catalog=[...agents,...local,...apis]
 const owner=catalog.find(p=>p.id===selected.provider&&p.enabled)
 const model=selected.model||(selected.provider==='builtin'?local[0]?.models[0]:agents.find(a=>a.id===provider)?.current)||''
 const access=useAccess()
 useEffect(()=>{if(!compact)return resetTrust},[compact])
 return <>
 <ModelChoice disabled={busy} loading={loading} providers={catalog} provider={selected.provider} model={model} effort={selected.effort} manage={manage} choose={choose}/>
 {!compact&&<Trust chat label="对话授权" disabled={busy||!owner?.models.includes(model)}
    scope={(owner?.name??'TriAI')+' · 当前对话'} agent={provider} options={['每次询问','只读']}
    value={access} onChange={setTrust}/>}
 </>
}
