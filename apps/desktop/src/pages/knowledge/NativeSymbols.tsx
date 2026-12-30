import {Button as UiButton} from '../../components/ui/Button'
import {Disclosure} from '../../components/ui/Disclosure'
import {useLayoutEffect,useMemo,useRef,useState} from 'react'
import {BookOpen,ChevronDown,Droplet,GitBranch} from 'lucide-react'
import {ServiceError,type ErrorCode,type Release,type Service} from '../../api/contracts'
import type {Management} from '../../api/repositoryManagement'
import {symbolLocation,type SymbolBinding} from '../../api/publication'
import {navigate} from '../../navigation/routes'
import {Field,Notice} from '../../ui/Controls'
import {Feedback} from '../../ui/feedback/Feedback'
import {useReadingFilter,usePinTarget,usePageReturn,useReturnFocus} from '../reading'
import {useRevoked} from '../honey/grant'
import {useWindow} from '../useWindow'
import {usePinned} from '../pinned'
import {DiffPages} from '../../components/kokonutui/ai-diff-review'
import {NativeDocuments} from './NativeDocuments'

type Props={
  context:Release;service:Service;target:string;selection?:string
  symbol?:Management['symbol'];grant?:AbortSignal
}
type Position=ReturnType<typeof symbolLocation>
type Entry={args:string[];position?:Position;binding?:SymbolBinding}
type Relation='R07'|'R09'|'R10'
const natural=(v:string)=>/^(0|[1-9][0-9]{0,127})$/.test(v)

async function select(service:Service,{workspace,release}:Release,relation:Relation,
  args:(string|null)[],signal:AbortSignal,cursor?:string){
  const reply=await service.call('query',{workspace,release,request:{op:'select',relation,args,
    limit:relation==='R10'?2:10,...(cursor===undefined?{}:{cursor})}},signal)
  if(signal.aborted)throw new ServiceError('CANCELLED')
  const page=reply.result
  if(reply.workspace!==workspace||reply.release!==release||page.op!=='select'||
    page.rows.some(row=>row.length!==3||row.some((v,i)=>!natural(v)||args[i]!==null&&args[i]!==v))||
    page.next_cursor!==null&&!page.rows.length)throw new ServiceError('BAD_FRAME')
  return page
}

async function position(props:Props,entity:string,signal:AbortSignal){
  const {symbol,grant,context:{workspace,release}}=props
  if(!symbol||!grant)return
  if(grant.aborted)throw new ServiceError('FORBIDDEN')
  try{
    const row=await symbol({workspace,release,symbol:entity},signal)
    if(signal.aborted||grant.aborted)throw new ServiceError('CANCELLED')
    if(row.release!==release)throw new ServiceError('BAD_FRAME')
    return symbolLocation(row.location)
  }catch(error){
    if(error instanceof ServiceError&&(error.code==='BAD_SOURCE'||error.code==='BAD_QUERY'))return
    throw error
  }
}

type Action={ref:(node:HTMLElement|null)=>void;onClickCapture:()=>void}
function HoneyLink({service,context,relation,args,button}:{
  service:Service;context:Release;relation:Relation;args:string[];button?:Action
}){
  const [failure,setFailure]=useState<ErrorCode>()
  const [busy,setBusy]=useState(false)
  const active=useRef<AbortController|null>(null)
  const focus=useReturnFocus('knowledge.honey')
  useLayoutEffect(()=>()=>active.current?.abort(),[])
  async function open(){
    if(active.current)return
    const request=new AbortController()
    active.current=request
    setBusy(true)
    setFailure(undefined)
    try{
      const {workspace,release}=context
      const reply=await service.call('explain',{workspace,release,view:'summary',subject:{relation,args}},request.signal)
      if(request.signal.aborted)return
      const result=reply.result
      if(reply.workspace!==workspace||reply.release!==release||reply.rule_version!=='triai/1'||
        result.view!=='summary'||result.relation!==relation||!result.member||
        JSON.stringify(result.args)!==JSON.stringify(args)||!/^[0-9a-f]{64}$/.test(result.honey_id))
        throw new ServiceError('BAD_FRAME')
      navigate({page:'honey',context,selection:result.honey_id})
    }catch(error){
      if(!request.signal.aborted)setFailure(error instanceof ServiceError?error.code:'UNAVAILABLE')
    }finally{
      active.current=null
      if(!request.signal.aborted)setBusy(false)
    }
  }
  if(failure)return <Feedback code={failure} retry={open}/>
  return <UiButton {...(button??focus(JSON.stringify([relation,args])))} onClick={open} disabled={busy}>
    <Droplet size={15} aria-hidden/>{relation==='R07'?'作用域蜜':relation==='R10'?'绑定蜜':'候选蜜'}
  </UiButton>
}

export function NativeSymbols(props:Props){
  const revoked=useRevoked(props.grant)
  const [binding,setBinding]=useState({grant:props.grant,service:props.service,symbol:props.symbol,epoch:0})
  if(binding.grant!==props.grant||binding.service!==props.service||binding.symbol!==props.symbol){
    setBinding({grant:props.grant,service:props.service,symbol:props.symbol,epoch:binding.epoch+1})
    return null
  }
  if(revoked||!natural(props.target)||props.selection!==undefined&&!natural(props.selection))return null
  return <SymbolPanel key={JSON.stringify([props.context.workspace,props.context.release,props.target,props.selection,binding.epoch])}
    {...props}/>
}

function SymbolPanel(props:Props){
  const {context,target,selection}=props
  const [open,setOpen]=useReadingFilter('symbols.open.'+JSON.stringify([
    context.workspace,context.release,target,selection,
  ]),false)
  // A default build target alone is not a request for the scope inventory.
  // Mounting Rows starts R07 or R09/R10, so defer it until explicit expansion.
  return <Disclosure className="aux-card" open={open} onOpenChange={setOpen} label={<><BookOpen size={16} aria-hidden/> {selection?'候选绑定':'声明与引用'}</>}>
    {open&&<Rows {...props}/>}
  </Disclosure>
}

function Rows(props:Props){
  const {context,service,target,selection}=props
  const {workspace,release}=context
  const relation=selection?'R09':'R07'
  const key=[workspace,release,relation,target,selection??'']
  const pin=usePinTarget()
  const actions=useRef(new Map<string,HTMLElement>())
  const [module,setModule]=useReadingFilter('symbol.module.'+JSON.stringify(key),'')
  const [kind,setKind]=useReadingFilter('symbol.kind.'+JSON.stringify(key),'')
  const check=useMemo(()=>async(scope:Release,signal:AbortSignal)=>{
    if(!selection)return {...scope,declaration:undefined}
    const result=await select(service,scope,'R10',[target,selection,null],signal)
    if(result.next_cursor!==null||result.rows.length>1)throw new ServiceError('BAD_FRAME')
    return {...scope,declaration:result.rows[0]?.[2]}
  },[target,selection,service])
  const unique=usePinned(context,check)
  const page=useWindow<Entry>(key,async(cursor,signal)=>{
    const query=await select(service,context,relation,[target,selection??null,null],signal,cursor)
    const items:Entry[]=[]
    for(const args of query.rows){
      const pos=await position(props,args[2],signal)
      const metadata=pos?.bindings?.filter(b=>b.target===target&&
        (selection?b.kind==='declaration':b.scope===args[1]))??[]
      if(metadata.length)for(const binding of metadata)items.push({args,position:pos,binding})
      else items.push({args,position:pos})
    }
    return {items,next_cursor:query.next_cursor,coverage:'complete'}
  },row=>JSON.stringify([row.args,row.binding?.scope]))
  const remember=usePageReturn(JSON.stringify(['symbols',...key]),page,id=>{
    const action=actions.current.get(id)
    if(!action)return false
    action.focus()
    return true
  })
  function action(id:string){
    return {ref:(node:HTMLElement|null)=>{if(node)actions.current.set(id,node);else actions.current.delete(id)},
      onClickCapture:()=>remember(id)}
  }
  const modules=new Set(page.rows.flatMap(row=>row.binding?[row.binding.module]:[]))
  if(module)modules.add(module)
  const visible=page.rows.filter(row=>(!module||row.binding?.module===module)&&
    (selection||!kind||(row.binding?.kind??'unknown')===kind))
  const candidates=new Set(page.rows.map(row=>row.args[2]))
  const bound=unique.data?unique.data.declaration:undefined
  const complete=!page.busy&&!page.failure&&!page.cursor
  const inconsistent=bound!==undefined&&complete&&!candidates.has(bound)
  function visit(page:'calls'|'knowledge',entity:string){
    pin(page,entity,target)
    navigate({page,context,selection:entity})
  }
  if(page.failure)return <Feedback code={page.failure} retry={page.more}/>
  if(inconsistent)return <Feedback code="BAD_FRAME"/>
  return <section aria-label={selection?'候选绑定':'作用域中的符号'} className="aux">
    {selection&&<NativeDocuments {...props} selection={selection}/>}
    <div className="workspace-line">
      <Field label="模块" value={module} onValueChange={nextValue=>setModule(nextValue)}>
        <Field.Option value="">全部</Field.Option>
        {[...modules].map(id=><Field.Option key={id} value={id}>{id}</Field.Option>)}
      </Field>
      {!selection&&<Field label="类型" value={kind} onValueChange={nextValue=>setKind(nextValue)}>
        <Field.Option value="">全部</Field.Option><Field.Option value="declaration">声明</Field.Option>
        <Field.Option value="reference">引用</Field.Option><Field.Option value="unknown">未标注</Field.Option>
      </Field>}
    </div>
    {selection&&(unique.data===false?<Feedback code={unique.failure??'UNAVAILABLE'} retry={unique.reload}/>:
      unique.data===undefined?<Notice>正在核对绑定…</Notice>:
      bound!==undefined?<div className="workspace-line"><p>引用 {selection} · 已绑定声明 {bound}</p>
        <HoneyLink service={service} context={context} relation="R10" args={[target,selection,bound]}/></div>:
        candidates.size>1?<Notice>未绑定 · 多个同名候选，存在歧义</Notice>:
          complete&&<Notice>{candidates.size===1?'未绑定 · 名称候选尚未解析为声明':'未查到唯一绑定'}</Notice>)}
    {visible.map(({args,position:pos,binding})=>{
      const entity=args[2]
      const id=JSON.stringify([args,binding?.scope])
      const declaration=!!selection||binding?.kind==='declaration'
      return <article key={id} className="aux-card">
        <p>{declaration?'声明':binding?'引用':'符号'} {entity} · 目标 {target}
          {binding?' · 模块 '+binding.module:' · 模块未登记'}
          {(!selection||binding)&&' · 作用域 '+(binding?.scope??args[1])}
          {bound===entity&&' · 已绑定'}</p>
        {binding?.signature?<DiffPages type="context" label="签名" text={binding.signature}/>:
          declaration&&<small>签名未提供</small>}
        {pos&&<p>文件 {pos.file} · 字节 {pos.start}–{pos.end}</p>}
        <div className="workspace-line">
          <UiButton {...action('read'+id)} onClick={()=>visit('knowledge',entity)}><BookOpen size={15} aria-hidden/>
            {declaration?'查看声明':'查看符号'}</UiButton>
          {declaration&&<UiButton {...action('calls'+id)} onClick={()=>visit('calls',entity)}><GitBranch size={15} aria-hidden/>查看调用</UiButton>}
          <HoneyLink service={service} context={context} relation={relation} args={args} button={action('honey'+id)}/>
        </div>
      </article>
    })}
    {page.busy?<Notice>正在读取符号…</Notice>:page.cursor?
      <UiButton onClick={page.more}><ChevronDown size={15} aria-hidden/>继续读取</UiButton>:
      !visible.length&&<Notice>{module||kind?'当前筛选无匹配项':selection?'暂无名称候选':'暂无符号'}</Notice>}
  </section>
}
