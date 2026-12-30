import {Button as UiButton} from '../../components/ui/Button'
import {useMemo,useSyncExternalStore,type ReactNode} from 'react'
import {Code2,Layers} from 'lucide-react'
import {ServiceError,type Release} from '../../api/contracts'
import {useReadingFilter} from '../reading'
import {SearchPage,type SearchHost} from './SearchPage'
import type {SearchRead} from './nativeSearch'

// Keep ordinary symbol lookup available on read-only installations.
export function SearchWorkspace({context,read,repositories,grant,children}:{
  context:Release;read?:SearchRead;repositories?:readonly string[];grant?:AbortSignal;children:ReactNode
}){
  const [cross,setCross]=useReadingFilter('search.cross',false)
  const revoked=useSyncExternalStore(listener=>{
    grant?.addEventListener('abort',listener)
    return ()=>grant?.removeEventListener('abort',listener)
  },()=>!grant||grant.aborted)
  const {workspace,release}=context
  const host=useMemo<SearchHost|undefined>(()=>{
    if(!read||!repositories?.length||!grant||revoked)return
    return {
      inline:true,repositories,
      async search(request,signal){
        if(grant.aborted||request.workspace!==workspace||request.release!==release||
          request.repository&&!repositories.includes(request.repository))throw new ServiceError('FORBIDDEN')
        const result=await read(request,signal)
        if(grant.aborted||result.items.some(hit=>!repositories.includes(hit.repository)))
          throw new ServiceError('FORBIDDEN')
        return result
      },
    }
  },[grant,revoked,read,repositories,workspace,release])
  if(!host)return <>{children}</>
  return <>
    <div className="lookup-switch" role="group" aria-label="检索范围">
      <UiButton aria-pressed={!cross} onClick={()=>setCross(false)}><Code2 aria-hidden/>代码检索</UiButton>
      <UiButton aria-pressed={cross} onClick={()=>setCross(true)}><Layers aria-hidden/>跨来源检索</UiButton>
    </div>
    {cross?<SearchPage context={context} host={host}/>:children}
  </>
}
