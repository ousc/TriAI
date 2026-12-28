import { createContext, useContext, useEffect, useRef, useState, type ReactNode } from 'react'
import type {Context} from '../api/contracts'
import type {Route} from '../navigation/routes'
import {sidebarRoute} from './index'

type Cache = Map<string,unknown>
const ReadingCache = createContext<Cache | null>(null)

// Per-grant memory only. Scope it further by release so a link to an older
// source can return to the original matrix, without inheriting its filters.
export function ReadingScope({release,children}:{release?:string;children:ReactNode}) {
  const partitions = useRef(new Map<string|undefined,Cache>())
  let cache = partitions.current.get(release)
  if (!cache) {
    cache = new Map()
    if (partitions.current.size >= 32) partitions.current.delete(partitions.current.keys().next().value)
    partitions.current.set(release,cache)
  }
  return <ReadingCache.Provider value={cache}>{children}</ReadingCache.Provider>
}
export function useReadingFilter<T>(key:string, initial:T) {
  const cache = useContext(ReadingCache)
  const [value,set] = useState<T>(()=>cache?.has(key) ? cache.get(key) as T : initial)
  useEffect(()=>{cache?.set(key,value)},[cache,key,value])
  return [value,set] as const
}

// Pin a destination's target before navigation. A previously opened
// declaration may also exist under a different build target.
export function usePinTarget(){
  const cache=useContext(ReadingCache)
  return (page:'knowledge'|'calls',entity:string,target:string)=>{
    cache?.set('read.target.'+page+'.'+entity,target)
  }
}

// The command palette and the rail share the same release and target rules.
// Resolve at activation, never while rendering a list of possible commands.
export function useWorkspaceLink(){
  const cache=useContext(ReadingCache)
  return (from:Route,page:Route['page'],verified?:Context)=>{
    const next=sidebarRoute(from,page,verified)
    if(verified&&next.selection&&(page==='knowledge'||page==='calls')){
      const target=cache?.get('read.target.'+from.page+'.'+next.selection)
      cache?.set('read.target.'+page+'.'+next.selection,
        typeof target==='string'&&verified.targets.includes(target)?target:'')
    }
    return next
  }
}

// The handle lives only in this authorized reading scope. Async results may
// mount well after back navigation, so restoration waits for that exact row.
export function useReturnFocus(page:string) {
  const cache = useContext(ReadingCache)
  const key = 'focus:'+page
  return (id:string)=>({
    onClickCapture:()=>{cache?.set(key,id)},
    ref:(node:HTMLButtonElement|null)=>{
      if (!node || cache?.get(key)!==id) return
      cache.delete(key)
      const active=document.activeElement
      if (!active || active===document.body || active.closest('header')) node.focus()
    }
  })
}

type ReturnPoint={id:string;requestId:string}
type Reader={requestId:string;busy:boolean;failure?:string;cursor?:string|null;more:()=>Promise<void>}

// Only store a stable cell identity and the number of reads already made.
// Release-scoped data, cursors and archive contents are fetched anew. Never
// walk further than the original query or take focus back from a new edit.
export function usePageReturn(key:string,page:Reader,focus:(id:string)=>boolean){
  const cache=useContext(ReadingCache)
  const slot='cell:'+key
  const [point]=useState(()=>cache?.get(slot) as ReturnPoint|undefined)
  useEffect(()=>{
    if(!point||!cache||cache.get(slot)!==point||page.busy)return
    const active=document.activeElement
    if(!page.failure&&(!active||active===document.body||active.closest('header'))){
      if(!focus(point.id)&&page.cursor&&BigInt(page.requestId)<BigInt(point.requestId)){
        void page.more()
        return
      }
    }
    cache.delete(slot)
  },[cache,slot,point,page,focus])
  return (id:string)=>cache?.set(slot,{id,requestId:page.requestId})
}
