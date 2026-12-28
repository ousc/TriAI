import {useId,useLayoutEffect,useRef,useState} from 'react'
import {Activity,FileCode2,FileText} from 'lucide-react'
import {nativeBridge,type NativeBridge} from '../../api/native'
import {protocol} from '../../api/generated'
import {SourceToggle} from '../../components/kokonutui/ai-sources'
import {composing} from '../../navigation/keyboard'
import {Notice} from '../../ui/Controls'
import type {Binding} from './ReplayPanel'
import {SourceViewer,type Anchor,type Archive,type Slice} from './SourceViewer'

type Request=Pick<Binding,'workspace'|'release'|'honey_id'|'relation'|'args'>&{context_pages:number}
type Bridge=NativeBridge&{archiveSource?:(request:Request)=>Promise<unknown>;positionSource?:unknown;callSource?:unknown}
type Capability=Bridge&Required<Pick<Bridge,'archiveSource'|'subscribePositionReset'>>
const id=(v:unknown):v is string=>typeof v==='string'&&/^(0|[1-9][0-9]{0,127})$/.test(v)
const label=(v:unknown):v is string=>typeof v==='string'&&!!v.trim()&&!/[\p{Cc}\p{Cs}]/u.test(v)
const runtime=(rule:string)=>rule==='R81'||rule==='R82'
function allowed(bridge:Bridge|undefined,binding:Binding):bridge is Capability{
  return !!bridge&&bridge.protocol===protocol&&bridge.workspace===binding.workspace&&
    label(bridge.generation)&&typeof bridge.subscribe==='function'&&typeof bridge.subscribePositionReset==='function'&&
    !bridge.positionSource&&!bridge.callSource&&typeof bridge.archiveSource==='function'&&
    binding.member&&binding.rule_version==='triai/1'&&/^[0-9a-f]{64}$/.test(binding.honey_id)&&
    /^R(04|36|38|56|57|60|61|62|64|80|81|82)$/.test(binding.relation)&&binding.args.every(id)
}
function parse(request:Request,reply:unknown):{anchor:Anchor;slice:Slice}{
  if(!reply||typeof reply!=='object'||Array.isArray(reply))throw Error()
  const data:Record<string,unknown>={}
  const fields=[...Object.keys(request),'kind','object','revision','location','start','end','size','more','offset','chunk']
  if(Reflect.ownKeys(reply).length!==fields.length)throw Error()
  for(const field of fields){
    const property=Object.getOwnPropertyDescriptor(reply,field)
    if(!property?.enumerable||!Object.hasOwn(property,'value'))throw Error()
    data[field]=property.value
  }
  const {workspace,release,honey_id,relation,args,context_pages}=request
  const {object,revision,location,start,end,size,more,offset,chunk}=data
  const kind=relation==='R04'?'code':runtime(relation)?'runtime':'document'
  if(workspace!==data.workspace||release!==data.release||honey_id!==data.honey_id||
    relation!==data.relation||context_pages!==data.context_pages||!Array.isArray(data.args)||
    JSON.stringify(args)!==JSON.stringify(data.args)||kind!==data.kind||!label(location)||
    !label(object)||!(/^s:.+$/u.test(object)||object.startsWith('n:')&&id(object.slice(2)))||
    !id(revision)||kind==='runtime'&&revision!==args[0]||!id(start)||!id(end)||!id(size)||
    !id(offset)||typeof more!=='boolean'||typeof chunk!=='string'||!chunk.length||chunk.length>87384)throw Error()
  const raw=atob(chunk)
  const lo=BigInt(offset),hi=lo+BigInt(raw.length),radius=BigInt(context_pages)*1024n
  if(raw.length>65536||btoa(raw)!==chunk||lo>BigInt(start)||BigInt(start)>=BigInt(end)||
    BigInt(end)>hi||hi>BigInt(size)||BigInt(start)-lo>radius||hi-BigInt(end)>radius||
    context_pages===64&&more)throw Error()
  return {anchor:{kind,object,revision,location,start,end},
    slice:{workspace,release,honey_id,object,revision,offset,size,more,bytes:Uint8Array.from(raw,c=>c.charCodeAt(0))}}
}

type View={anchor:Anchor;archive:Archive}
function PrivateWindow({bridge,binding}:{bridge:Capability;binding:Binding}){
  const [view,set]=useState<View|'busy'|'failed'|'denied'|'retired'>()
  const session=useRef<AbortController|null>(null)
  const button=useRef<HTMLButtonElement>(null)
  const panel=useId()
  const {workspace,release,honey_id,relation,args}=binding
  const {generation,archiveSource,subscribe,subscribePositionReset}=bridge
  function stop(){session.current?.abort();session.current=null}
  useLayoutEffect(()=>{
    let live=true
    const reset=()=>{if(live&&session.current){stop();set('failed')}}
    const retire=()=>{if(live){live=false;stop();set('retired')}}
    const remove:(()=>void)[]=[]
    window.addEventListener('pagehide',retire)
    try{
      remove.push(subscribe.call(bridge,event=>{if(event!=='connected')retire()}))
      remove.push(subscribePositionReset.call(bridge,reset))
      if(remove.some(fn=>typeof fn!=='function'))retire()
    }catch{retire()}
    return ()=>{
      live=false
      stop()
      window.removeEventListener('pagehide',retire)
      for(const fn of remove)try{fn()}catch{/* already revoked */}
    }
  },[bridge,generation,archiveSource,subscribe,subscribePositionReset])
  if(view==='retired'||view==='denied')return <Notice tone="error">原文不可用</Notice>
  function close(){stop();set(undefined);button.current?.focus()}
  async function open(){
    const job=new AbortController()
    session.current=job
    set('busy')
    async function page(context_pages:number,signal:AbortSignal){
      function check(){
        if(signal.aborted||job.signal.aborted||session.current!==job||nativeBridge()!==bridge||
          bridge.generation!==generation||bridge.archiveSource!==archiveSource||
          bridge.subscribe!==subscribe||bridge.subscribePositionReset!==subscribePositionReset||
          !allowed(bridge,binding))throw Error()
      }
      check()
      const request={workspace,release,relation,args:[...args],honey_id,context_pages}
      const reply=await archiveSource.call(bridge,{...request,args:[...args]})
      check()
      return parse(request,reply)
    }
    try{
      const {anchor,slice}=await page(0,job.signal)
      if(job.signal.aborted)return
      const archive:Archive={grant:job.signal,async read(request,signal){
        if(signal.aborted||job.signal.aborted||request.workspace!==workspace||request.release!==release||
          request.honey_id!==honey_id||JSON.stringify(request.anchor)!==JSON.stringify(anchor))throw Error()
        if(request.contextPages===0)return slice
        const expanded=await page(request.contextPages,signal)
        if(JSON.stringify(expanded.anchor)!==JSON.stringify(anchor))throw Error()
        return expanded.slice
      }}
      set({anchor,archive})
    }catch(error){
      if(!job.signal.aborted)set(error instanceof Error&&error.message==='FORBIDDEN'?'denied':'failed')
    }
  }
  return <section className="aux-card" onKeyDown={event=>{
    if(view&&event.key==='Escape'&&!event.defaultPrevented&&!composing(event.nativeEvent)&&
        !event.altKey&&!event.ctrlKey&&!event.metaKey){event.preventDefault();close()}
  }}>
    <div className="aux-line">
      {relation==='R04'?<><FileCode2 aria-hidden/>源码</>:
        runtime(relation)?<><Activity aria-hidden/>运行记录</>:<><FileText aria-hidden/>文档</>}
      <SourceToggle ref={button} aria-expanded={!!view} aria-controls={view?panel:undefined}
        onClick={()=>view?close():void open()}/>
    </div>
    {view&&<div id={panel}>{view==='busy'?<Notice>读取归档…</Notice>:view==='failed'?
      <Notice tone="error">归档读取失败</Notice>:
      <SourceViewer context={{workspace,release}} honey_id={honey_id} {...view}/>}</div>}
  </section>
}

export function ArchiveExcerpt({binding}:{binding:Binding}){
  const bridge=nativeBridge() as Bridge|undefined
  return allowed(bridge,binding)?<PrivateWindow key={JSON.stringify([bridge.generation,binding])}
    binding={binding} bridge={bridge}/>:null
}
