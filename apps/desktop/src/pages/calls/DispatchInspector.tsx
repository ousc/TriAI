import {Button as UiButton} from '../../components/ui/Button'
import { Select } from '@/components/ui/Select'
import {useId,useLayoutEffect,useMemo,useRef,useState,type ReactNode} from 'react'
import './calls.css'
import {ChevronDown,Droplet,FileSearch,GitBranch,GitCommitHorizontal,GitFork} from 'lucide-react'
import {ServiceError,type ErrorCode,type Release,type Service} from '../../api/contracts'
import {symbolLocation} from '../../api/publication'
import type {Management} from '../../api/repositoryManagement'
import {navigate} from '../../navigation/routes'
import {Feedback} from '../../ui/feedback/Feedback'
import {useRevoked} from '../honey/grant'
import {usePinned} from '../pinned'
import {usePinTarget,useReadingFilter,useReturnFocus} from '../reading'
import {useWindow} from '../useWindow'
import type {DirectCall} from './CallBranchRow'

type Props={
  context:Release; service:Service; target:string; row:DirectCall; description:string
  symbol?:Management['symbol']; grant?:AbortSignal
}
type Relation='R18'|'R02'|'R01'
type Lookup=Pick<Props,'context'|'service'> & {relation:Relation;args:(string|null)[]}
const natural=(value:unknown):value is string=>typeof value==='string'&&/^(0|[1-9][0-9]{0,127})$/.test(value)
const labels={R18:'派发候选',R02:'依赖版本',R01:'仓库提交'}
const empty={R18:'暂无派发候选',R02:'未找到直接依赖',R01:'未找到对应仓库'}

function Evidence({context,service,relation,args}:Omit<Lookup,'args'> & {args:string[]}){
  const [error,setError]=useState<ErrorCode>()
  const [busy,setBusy]=useState(false)
  const active=useRef<AbortController|null>(null)
  useLayoutEffect(()=>()=>active.current?.abort(),[])
  async function open(){
    if(active.current)return
    const controller=new AbortController()
    active.current=controller
    setBusy(true)
    setError(undefined)
    try{
      const {workspace,release}=context
      const reply=await service.call('explain',{workspace,release,subject:{relation,args},view:'summary'},controller.signal)
      if(controller.signal.aborted)return
      const summary=reply.result
      if(reply.workspace!==workspace||reply.release!==release||reply.rule_version!=='triai/1'||
        summary.view!=='summary'||summary.relation!==relation||summary.member!==true||
        JSON.stringify(summary.args)!==JSON.stringify(args)||!/^[0-9a-f]{64}$/.test(summary.honey_id)){
        throw new ServiceError('BAD_FRAME')
      }
      navigate({page:'honey',context:{workspace,release},selection:summary.honey_id})
    }catch(err){
      if(!controller.signal.aborted)setError(err instanceof ServiceError?err.code:'UNAVAILABLE')
    }finally{
      active.current=null
      if(!controller.signal.aborted)setBusy(false)
    }
  }
  if(error)return <Feedback code={error} retry={open}/>
  return <UiButton type="button" onClick={open} disabled={busy}>
    <Droplet size={15} aria-hidden/>{busy?'核对中…':labels[relation]+'蜜'}
  </UiButton>
}

function Matches({context,service,relation,args,children}:Lookup & {children:(row:string[])=>ReactNode}){
  const {workspace,release}=context
  const page=useWindow<string[]>([workspace,release,'dispatch',relation,JSON.stringify(args)],async(cursor,signal)=>{
    const reply=await service.call('query',{workspace,release,request:{op:'select',relation,args,limit:10,
      ...(cursor?{cursor}:{})}},signal)
    if(signal.aborted)throw new ServiceError('CANCELLED')
    const result=reply.result
    if(reply.workspace!==workspace||reply.release!==release||result.op!=='select'||result.rows.length>10||
      result.rows.some(row=>row.length!==args.length||row.some((v,i)=>!natural(v)||args[i]!==null&&args[i]!==v))||
      result.next_cursor!==null&&!result.rows.length)throw new ServiceError('BAD_FRAME')
    return {items:result.rows,next_cursor:result.next_cursor,coverage:'complete'}
  },row=>JSON.stringify(row))
  return <>
    {page.rows.length>0&&<ul aria-label={labels[relation]} className="call-choices">
      {page.rows.map(row=><li key={JSON.stringify(row)}
        aria-label={relation==='R18'?'实现 '+row[2]:relation==='R01'?'仓库 '+row[1]:'修订 '+row[3]}>
        {children(row)}
        <Evidence context={context} service={service} relation={relation} args={row}/>
      </li>)}
    </ul>}
    {page.busy?<span role="status">正在读取{labels[relation]}…</span>:
      page.failure?<Feedback code={page.failure} retry={page.more}/>:
      page.cursor?<UiButton type="button" onClick={page.more}><ChevronDown aria-hidden/>更多{labels[relation]}</UiButton>:
      !page.rows.length&&<span role="status">{empty[relation]}</span>}
  </>
}

function Revisions({context,service,from,to}:Pick<Props,'context'|'service'> & {from:string;to:string}){
  const [selected,select]=useState<string>()
  // Only the host can associate a declaration with a module. Preserve the
  // workspace key returned by R02: the public workspace label is not a Nat.
  return <Matches context={context} service={service} relation="R02" args={[null,from,to,null]}>
    {([workspace,,,revision])=>{
      const key=JSON.stringify([workspace,revision])
      return <>
        <span>工作区 {workspace} · 修订 {revision}</span>
        <UiButton type="button" aria-expanded={selected===key}
          onClick={()=>select(selected===key?undefined:key)}>
          <GitCommitHorizontal size={15} aria-hidden/>查看仓库
        </UiButton>
        {selected===key&&<Matches context={context} service={service} relation="R01"
          args={[workspace,null,revision]}>
          {([,repo])=><span>仓库 {repo} · 修订 {revision}</span>}
        </Matches>}
      </>
    }}
  </Matches>
}

// A symbol may have more than one scope at the requested target. Never
// pick one by row order and never infer a repository from a file name.
function Binding({context,service,target,row,symbol,grant,entity}:Props & {entity:string}){
  const read=useMemo(()=>async(scope:Release,signal:AbortSignal)=>{
    if(!symbol||!grant||grant.aborted)throw new ServiceError('FORBIDDEN')
    const position=async(id:string)=>{
      if(grant.aborted||signal.aborted)throw new ServiceError('CANCELLED')
      const result=await symbol({...scope,symbol:id},signal)
      if(grant.aborted||signal.aborted)throw new ServiceError('CANCELLED')
      if(result.release!==scope.release)throw new ServiceError('BAD_FRAME')
      const location=symbolLocation(result.location)
      const bindings=location.bindings?.filter(b=>b.target===target&&b.kind==='declaration')??[]
      return {location,bindings,modules:[...new Set(bindings.map(b=>b.module))]}
    }
    const callee=await position(entity)
    let caller
    try{caller=row.caller===entity?callee:await position(row.caller)}
    catch(err){
      if(!(err instanceof ServiceError)||!['BAD_SOURCE','BAD_QUERY'].includes(err.code))throw err
    }
    return {...scope,callee,caller}
  },[entity,target,row.caller,symbol,grant])
  const {data,failure,reload}=usePinned(context,read)
  const [pair,choose]=useState('')
  if(data===false)return failure==='BAD_SOURCE'||failure==='BAD_QUERY'?<span>声明位置不可用</span>:
    <Feedback code={failure??'UNAVAILABLE'} retry={reload}/>
  if(!data)return <span role="status">正在读取声明…</span>
  const {location,bindings,modules}=data.callee
  const from=data.caller?.modules??[]
  const unique=from.length===1&&modules.length===1
  const pairs=from.flatMap(a=>modules.map(b=>[a,b] as const))
  const match=unique?pairs[0]:pairs.find(([a,b])=>pair===a+':'+b)
  return <section aria-label={'声明位置 · '+entity}>
    <span>文件 {location.file} · 字节 {location.start}–{location.end}</span>
    {bindings.map(b=><div key={b.scope}>模块 {b.module} · 作用域 {b.scope}
      {b.signature&&<pre><code>{b.signature}</code></pre>}</div>)}
    {!pairs.length?<span>模块绑定不可用</span>:!unique&&<label>模块路径
      <Select aria-label="模块路径" value={pair} onValueChange={nextValue=>choose(nextValue)}>
        <Select.Option value="">选择模块</Select.Option>
        {pairs.map(([a,b])=><Select.Option key={a+':'+b} value={a+':'+b}>{a} → {b}</Select.Option>)}
      </Select>
    </label>}
    {match&&(match[0]===match[1]?<span>同一模块 · {match[0]}</span>:<>
      <span>模块 {match[0]} → {match[1]}</span>
      <Revisions key={match.join(':')} context={context} service={service} from={match[0]} to={match[1]}/>
    </>)}
  </section>
}

function Inspector(props:Props){
  const {context,service,row,target,symbol,grant}=props
  const {workspace,release}=context
  const pin=usePinTarget()
  const key=JSON.stringify([workspace,release,target,row.caller,row.site,row.callee])
  const focus=useReturnFocus('calls.dispatch')
  const [open,toggle]=useReadingFilter('calls.dispatch.'+key,false)
  const [inspect,select]=useState<string>()
  const panel=useId()
  function visit(page:'knowledge'|'calls',entity:string){
    pin(page,entity,target)
    navigate({page,context:{workspace,release},selection:entity})
  }
  if(!row.site)return null
  return <>
    <UiButton {...focus(key)} type="button" aria-describedby={props.description}
      aria-expanded={open} aria-controls={open?panel:undefined}
      onClick={()=>toggle(!open)}>
      <GitFork size={15} aria-hidden/>派发候选
    </UiButton>
    {open&&<section id={panel} className="reader-position call-dispatch" aria-label={'派发候选 · '+row.site}>
      <span>静态候选 · 构建目标 {target} · 调用点 {row.site}</span>
      <Matches context={context} service={service} relation="R18" args={[target,row.site,null]}>
        {([,,entity])=><>
          <strong>实现 {entity}</strong>
          <UiButton type="button" onClick={()=>visit('knowledge',entity)}>
            <FileSearch aria-hidden size={15}/>查看声明
          </UiButton>
          <UiButton type="button" onClick={()=>visit('calls',entity)}>
            <GitBranch aria-hidden size={15}/>查看调用
          </UiButton>
          {symbol&&grant&&<UiButton type="button" aria-expanded={inspect===entity}
            onClick={()=>select(inspect===entity?undefined:entity)}>位置与绑定</UiButton>}
          {inspect===entity&&symbol&&grant&&<Binding {...props} entity={entity}/>}
        </>}
      </Matches>
    </section>}
  </>
}

export function DispatchInspector(props:Props){
  const {target,context,row,service,symbol,grant}=props
  const revoked=useRevoked(grant)
  const [session,reset]=useState({service,symbol,grant,epoch:0})
  if(session.service!==service||session.symbol!==symbol||session.grant!==grant){
    reset({service,symbol,grant,epoch:session.epoch+1})
    return null
  }
  if(revoked||![target,row.caller,row.callee,row.site].every(natural))return null
  return <Inspector {...props} key={JSON.stringify([context.workspace,context.release,target,row.caller,
    row.callee,row.site,session.epoch])}/>
}
