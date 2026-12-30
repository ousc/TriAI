import {createContext,useCallback,useContext,useState} from 'react'
import {routeTo,useBrowserRoute} from './browserRoute'

export const BrowserNavigation=createContext(false)

export function useSessionTab<T extends string>(slot:'page'|'settings'|'pulls'|'agent'|'layout',initial:T,allowed:readonly string[]){
  const enabled=useContext(BrowserNavigation)
  const params=useBrowserRoute()
  const [local,setLocal]=useState<T>(initial)
  const requested=params.get(slot)
  const value=enabled?(requested&&allowed.includes(requested)?requested as T:initial):local
  const select=useCallback((next:T)=>{
    if(!enabled){setLocal(next);return}
    if(slot==='page')routeTo({page:next})
    else if(slot==='pulls')routeTo({pulls:next,repo:undefined,pr:undefined,file:undefined})
    else routeTo({[slot]:next})
  },[enabled,slot])
  return [value,select] as const
}
