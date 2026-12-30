import {Button as UiButton} from '../../components/ui/Button'
import {useLayoutEffect,useRef,useState} from 'react'
import type {Service} from '../../api/contracts'
import {navigate} from '../../navigation/routes'
import {Notice} from '../../ui/Controls'

// Job completion can mean an index repair or a no-op. Only the read service
// can name a published version, independently of the scheduler's revision.
export function PublishedRelease({workspace,release,service,grant,checkpoint}:{
  workspace:string;release?:string;service:Service;grant:AbortSignal;checkpoint?:string
}){
  const [candidate,setCandidate]=useState<string>()
  const [checking,setChecking]=useState(false)
  const [failure,setFailure]=useState(false)
  const open=useRef<(id:string)=>void>(()=>{})
  const refresh=useRef<()=>void>(()=>{})
  useLayoutEffect(()=>{
    let current:AbortController|undefined
    let timer:ReturnType<typeof setTimeout>|undefined
    let switching=false
    function stop(){
      clearTimeout(timer)
      current?.abort()
      open.current=()=>{}
      refresh.current=()=>{}
    }
    async function check(requested?:string){
      if(grant.aborted||switching)return
      clearTimeout(timer)
      current?.abort()
      const request=new AbortController()
      current=request
      const active=()=>!request.signal.aborted&&!grant.aborted
      switching=requested!==undefined
      setChecking(switching)
      try{
        const latest=await service.call('context',{workspace},request.signal)
        if(!active())return
        if(latest.workspace!==workspace||!latest.release.trim()||/[\p{Cc}\ufffd]/u.test(latest.release)){
          setCandidate(undefined)
          setFailure(switching)
          return
        }
        const next=latest.release===release?undefined:latest.release
        setCandidate(next)
        if(!requested)return
        if(requested!==next){
          setFailure(true)
          return
        }
        const target={workspace,release:requested}
        const pinned=await service.call('context',target,request.signal)
        if(!active())return
        if(pinned.workspace!==workspace||pinned.release!==requested){
          setFailure(true)
          return
        }
        navigate({page:'tasks',context:target})
      }catch{
        if(active()){
          setCandidate(undefined)
          if(switching)setFailure(true)
        }
      }finally{
        if(active()){
          switching=false
          setChecking(false)
          timer=setTimeout(()=>void check(),15000)
        }
      }
    }
    open.current=id=>{setFailure(false);void check(id)}
    refresh.current=()=>void check()
    grant.addEventListener('abort',stop,{once:true})
    return ()=>{grant.removeEventListener('abort',stop);stop()}
  },[workspace,release,service,grant])
  useLayoutEffect(()=>{
    refresh.current()
  },[workspace,release,service,grant,checkpoint])
  if(grant.aborted)return null
  return <>
    {release&&<p>当前可查发布 · {release}</p>}
    {candidate&&<div className="aux-line">
      <span>默认发布 · {candidate}</span>
      <UiButton disabled={checking} onClick={()=>open.current(candidate)}>{checking?'正在核对…':'切换到此发布'}</UiButton>
    </div>}
    {failure&&<Notice tone="error">发布核对失败，未切换</Notice>}
  </>
}
