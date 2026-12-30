import {createContext,useContext,useLayoutEffect,useState} from 'react'

export const repositoryViewKey='triai.browser.repository-view.v1'
export const BrowserNavigation=createContext(false)

// Store only known navigation IDs in this browser tab. Never serialize page state.
export function useSessionTab<T extends string>(slot:string,initial:T,allowed:readonly string[]){
  const enabled=useContext(BrowserNavigation)
  const key='triai.browser.navigation.'+slot+'.v1'
  const [value,set]=useState<T>(()=>{
    if(enabled)try{
      const saved=sessionStorage.getItem(key)
      if(saved!==null&&allowed.includes(saved))return saved as T
    }catch{/* Storage can be unavailable in a private window. */}
    return initial
  })
  useLayoutEffect(()=>{
    if(enabled&&allowed.includes(value))try{
      sessionStorage.setItem(key,value)
    }catch{/* Navigation still works in memory. */}
  },[enabled,key,value,allowed])
  return [value,set] as const
}
