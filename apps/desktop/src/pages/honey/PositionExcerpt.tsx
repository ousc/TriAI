import {Button as UiButton} from '../../components/ui/Button'
import {useId,useLayoutEffect,useMemo,useRef,useState} from 'react'
import {ChevronUp,FileCode2,RefreshCw,X} from 'lucide-react'
import {ServiceError,type Release,type Service} from '../../api/contracts'
import {positionHoney} from '../../api/positionHoney'
import {positionSource} from '../../api/positionSource'
import {nativeBridge} from '../../api/native'
import Loader from '../../components/kokonutui/loader'
import {composing} from '../../navigation/keyboard'
import {Notice} from '../../ui/Controls'
import {ByteRange} from './SourceViewer'

type Props={context:Release;subject:Awaited<ReturnType<typeof positionHoney>>;description:string}&(
  {hit:{start:string;length:number};service?:never}|{service:Service;hit?:never}
)
export function PositionExcerpt({context,hit,subject,description,service}:Props){
  const {workspace,release}=context
  const read=useMemo(()=>positionSource({workspace,release}),[workspace,release])
  const [state,show]=useState<'busy'|'failed'|'revoked'|'denied'|{text:string;offset:string}>()
  const request=useRef<AbortController|null>(null)
  const trigger=useRef<HTMLButtonElement>(null)
  const fragment=useRef<HTMLDivElement>(null)
  useLayoutEffect(()=>{
    if(service&&typeof state==='object'&&document.activeElement===trigger.current)fragment.current?.focus()
  },[service,state])
  const panel=useId()
  function cancel(){
    const pending=request.current
    request.current=null
    pending?.abort()
  }
  useLayoutEffect(()=>{
    const bridge=nativeBridge()
    if(!read)return
    const retire=()=>{cancel();show('revoked')}
    if(!bridge){retire();return}
    const generation=bridge.generation
    let active=true
    function reset(){
      if(!active)return
      if(bridge!==nativeBridge()||generation!==bridge?.generation||workspace!==bridge?.workspace){retire();return}
      cancel()
      // A private pipe interruption invalidates bytes, never a denial.
      show(previous=>previous==='revoked'||previous==='denied'?previous:undefined)
    }
    const stops:(()=>void)[]=[]
    function dispose(){
      active=false
      cancel()
      window.removeEventListener('pagehide',retire)
      for(const stop of stops){
        try{stop()}catch{/* The window may already have retired its reader. */}
      }
    }
    try{
      const stop=bridge.subscribe(event=>{
        if(active&&(event!=='connected'||bridge!==nativeBridge()||generation!==bridge.generation))retire()
      })
      if(typeof stop!=='function'){retire();return dispose}
      stops.push(stop)
      if(bridge.subscribePositionReset!==undefined){
        const unsubscribe=bridge.subscribePositionReset(reset)
        if(typeof unsubscribe!=='function'){retire();return dispose}
        stops.push(unsubscribe)
      }
    }catch{retire();return dispose}
    window.addEventListener('pagehide',retire)
    return dispose
  },[read,workspace])
  if(!read||state==='revoked')return null
  if(state==='denied')return <Notice tone="error">原文不可用</Notice>
  function close(){
    cancel()
    show(undefined)
    trigger.current?.focus()
  }
  async function load(){
    if(!read||request.current)return
    const controller=new AbortController()
    request.current=controller
    show('busy')
    try{
      if(service){
        // A URL carries only a handle. Bind it again to a unique file
        // before asking the separate archive grant for any private bytes.
        const bound=await positionHoney(service,{workspace,release},subject.entity,controller.signal)
        if(controller!==request.current)return
        if(bound.honey_id!==subject.honey_id||bound.file!==subject.file||bound.entity!==subject.entity)
          throw new ServiceError('BAD_SOURCE')
      }
      const {text,offset}=await read(subject,controller.signal)
      if(controller!==request.current)return
      // The syntax range is half-open in UTF-8 bytes, not UTF-16 code units.
      if(hit&&(offset!==hit.start||new TextEncoder().encode(text).length!==hit.length))
        throw new ServiceError('BAD_SOURCE')
      show({text,offset})
    }catch(error){
      if(controller!==request.current)return
      show(error instanceof ServiceError&&['FORBIDDEN','UNAUTHORIZED','NO_RELEASE'].includes(error.code)
        ?'denied':'failed')
    }finally{
      if(controller===request.current)request.current=null
    }
  }
  const expanded=state!==undefined
  return <div className={service?'aux-line':'contents'} onKeyDown={event=>{
    if(!expanded||event.key!=='Escape'||event.defaultPrevented||event.ctrlKey||event.altKey||
      event.metaKey||composing(event.nativeEvent))return
    event.preventDefault()
    close()
  }}>
    <UiButton type="button" ref={trigger} aria-describedby={description} aria-expanded={expanded}
      aria-controls={expanded?panel:undefined} onClick={()=>expanded?close():void load()}>
      {expanded?<ChevronUp aria-hidden/>:<FileCode2 aria-hidden/>}{expanded?'收起原文':'查看原文'}
    </UiButton>
    {expanded&&(typeof state==='object'?<>
      {service&&<ByteRange {...state}/>}
      <div ref={fragment} className="reader-excerpt" id={panel} role="region" tabIndex={0} aria-label={'位置原文 · '+subject.entity}>
        <code>{service?<mark style={{textDecoration:'underline'}}>{state.text}</mark>:state.text}</code>
      </div></>:
      <div id={panel} className="reader-excerpt-actions">
        {state==='busy'?<>
          <Loader className="reader-loader" title="正在读取原文…" size="sm"/>
          <UiButton type="button" onClick={close}><X aria-hidden/>取消读取</UiButton>
        </>:<>
          <Notice tone="error">原文不可用</Notice>
          <UiButton type="button" onClick={()=>{trigger.current?.focus();void load()}}><RefreshCw aria-hidden/>重试</UiButton>
        </>}
      </div>)}
  </div>
}
