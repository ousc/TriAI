import {useMemo,useSyncExternalStore} from 'react'

// Keep workspace links in the fragment. Only identifiers belong here, never
// access URLs, credentials, PR bodies, source text or authorization decisions.
type Field='page'|'settings'|'pulls'|'agent'|'layout'|'repo'|'id'|'branch'|'commit'|'tab'|'file'|'line'|'end'|'pr'
export type RouteChange=Partial<Record<Field,string|number|undefined>>
const event='triai:browser-route'
const read=()=>location.hash
function listen(update:()=>void){
  const events=['popstate','hashchange',event]
  for(const name of events)window.addEventListener(name,update)
  return ()=>{for(const name of events)window.removeEventListener(name,update)}
}
function parse(hash:string){
  const [,page,query]=/^#\/([a-z]+)(?:\?(.*))?$/.exec(hash)??[]
  const params=new URLSearchParams(query)
  params.delete('page')
  if(page)params.set('page',page)
  return params
}
export const currentRoute=()=>parse(read())
export function useBrowserRoute(){
  const hash=useSyncExternalStore(listen,read,()=>'')
  return useMemo(()=>parse(hash),[hash])
}
export function routeTo(change:RouteChange,replace=false){
  const previous=currentRoute()
  const page=change.page??previous.get('page')??'repositories'
  const params=change.page?new URLSearchParams():previous
  params.delete('page')
  for(const [key,value] of Object.entries(change)){
    if(key==='page')continue
    if(value==null||value==='')params.delete(key)
    else params.set(key,String(value))
  }
  params.sort()
  const hash='#/'+page+(params.size?'?'+params:'')
  if(hash===location.hash)return
  if(replace)history.replaceState(null,'',hash)
  else history.pushState(null,'',hash)
  window.dispatchEvent(new Event(event))
}
export function sourceLocation(params:URLSearchParams){
  const path=params.get('file')
  if(!path||path.split('/').some(p=>!p||p==='.'||p==='..')||/[\\\p{Cc}]/u.test(path))return
  const number=(key:string)=>{const n=Number(params.get(key));return Number.isSafeInteger(n)&&n>0?n:0}
  const line=number('line'),end=number('end')
  return {path,line,endLine:line&&end>=line?end:undefined}
}
