import {Button as UiButton} from '../../components/ui/Button'
import {ServiceError} from '../../api/contracts'
import {useId,useLayoutEffect,useRef,useState} from 'react'
import {available,type CallBinding,type CallSource,type Fragment} from '../../api/callSource'
import {composing} from '../../navigation/keyboard'
import {Notice} from '../../ui/Controls'
import {useRevoked} from './grant'
import {HoneyPulse} from './HoneyPulse'
import {ByteRange} from './SourceViewer'
import AISources, {SourceToggle} from '../../components/kokonutui/ai-sources'

export function CallExcerpt({binding,source,inCell=false}:{binding:CallBinding;source?:CallSource;inCell?:boolean}){
  const revoked=useRevoked(source?.grant)
  if(!source||!available(binding,source.workspace))return <Notice>
    仅限关系摘要
  </Notice>
  if(revoked)return <Notice tone="error">原文授权已撤销</Notice>
  const {workspace,release,honey_id,args}=binding
  return <Excerpt key={JSON.stringify([workspace,release,source.repository,honey_id,args])}
    binding={binding} source={source} inCell={inCell}/>
}

type State={source:CallSource}&(
  | {value?:Fragment}
  | {value:false;archiveError:boolean}
  | {value:'denied'}
)
function Excerpt({binding,source,inCell}:{binding:CallBinding;source:CallSource;inCell:boolean}){
  const [state,set]=useState<State>()
  const active=useRef<AbortController|null>(null)
  const trigger=useRef<HTMLButtonElement>(null)
  const retry=useRef<HTMLButtonElement>(null)
  const excerpt=useRef<HTMLPreElement>(null)
  const id=useId()
  const current=state?.source===source?state:undefined
  useLayoutEffect(()=>{
    set(undefined)
    return ()=>{active.current?.abort();active.current=null}
  },[source])
  useLayoutEffect(()=>{
    if(trigger.current!==document.activeElement)return
    if(current?.value===false)retry.current?.focus()
    else if(current?.value&&current.value!=='denied')excerpt.current?.focus()
  },[current])
  function close(){
    active.current?.abort()
    active.current=null
    set(undefined)
    const button=trigger.current
    if(inCell)button?.closest('td')?.focus()
    else button?.focus()
  }
  async function open(){
    if(active.current||source.grant.aborted||!available(binding,source.workspace))return
    const job=new AbortController()
    active.current=job
    // The retry control unmounts during the request. Leave keyboard focus
    // on the disclosure unless the user has already moved somewhere else.
    if(inCell||retry.current===document.activeElement)trigger.current?.focus()
    set({source})
    try{
      const value=await source.read(binding,job.signal)
      if(active.current===job&&!job.signal.aborted&&!source.grant.aborted)set({source,value})
    }catch(error){
      if(active.current!==job||job.signal.aborted||source.grant.aborted)return
      const code=error instanceof ServiceError?error.code:undefined
      // A single R18 denial leaves the session and other summaries usable.
      if(code==='NO_RELEASE'||code==='FORBIDDEN'||code==='UNAUTHORIZED'){
        if(inCell&&trigger.current===document.activeElement)trigger.current?.closest('td')?.focus()
        set({source,value:'denied'})
      }
      else set({source,value:false,archiveError:code==='BAD_SOURCE'})
    }finally{
      if(active.current===job)active.current=null
    }
  }
  if(current?.value==='denied')return <Notice tone="error">原文不可用</Notice>
  const content=<>
    <SourceToggle ref={trigger} data-call-toggle={inCell?'':undefined} aria-expanded={!!current} aria-controls={current?id:undefined}
      onClick={()=>current?close():void open()}/>
    {current&&<div id={id}>
      {current.value===false?<>
        <Notice id={id+'-error'} tone="error">调用原文读取失败{current.archiveError&&' · 归档异常'}</Notice>
        <UiButton type="button" ref={retry} aria-describedby={id+'-error'} onClick={()=>void open()}>重试</UiButton>
      </>:
        !current.value?<Notice>正在读取原文…</Notice>:<>
          <p><HoneyPulse/>{'字节偏移 · '+current.value.offset}</p>
          <ByteRange {...current.value}/>
          <pre ref={excerpt} role="region" aria-label="调用原文" tabIndex={0}
            className="max-h-72 max-w-full overflow-auto whitespace-pre-wrap [overflow-wrap:anywhere]">
            <mark style={{textDecoration:'underline'}}>{current.value.text}</mark>
          </pre>
        </>}
    </div>}
  </>
  return <div onKeyDown={e=>{
    if(!current||e.key!=='Escape'||e.defaultPrevented||composing(e.nativeEvent)||
      e.ctrlKey||e.altKey||e.metaKey)return
    e.preventDefault()
    close()
  }}>
    {inCell?content:<>
    <AISources sources={[{
      id:JSON.stringify([binding.workspace,binding.release,binding.honey_id,source.repository,binding.args]),
      kind:'code',title:'仓库 · '+source.repository,content,
    }]}/>
    </>}
  </div>
}
