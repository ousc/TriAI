import {Button as UiButton} from '../../components/ui/Button'
import {Disclosure} from '../../components/ui/Disclosure'
import {useRef} from 'react'
import {GitBranch,MoveRight,ChevronDown} from 'lucide-react'
import {checkSourcePage,orderedId,ServiceError,type Outputs,type Release,type Service} from '../../api/contracts'
import {navigate} from '../../navigation/routes'
import {Notice} from '../../ui/Controls'
import {Feedback} from '../../ui/feedback/Feedback'
import {usePinTarget,useReadingFilter,useReturnFocus} from '../reading'
import {useWindow} from '../useWindow'

type Row=Extract<Outputs['query']['result'],{op:'source_symbols'}>['rows'][number]
type Props={service:Service;context:Release;entity?:string;target:string}

export function SourceSymbols(props:Props){
  const [open,setOpen]=useReadingFilter('static-calls.'+JSON.stringify([props.context.workspace,
    props.context.release,props.entity]),false)
  return <Disclosure className="aux-card" open={open} onOpenChange={setOpen} label={<><GitBranch size={16} aria-hidden/> 静态调用</>}>
    {open&&<SourceRows {...props}/>}
  </Disclosure>
}

function SourceRows({service,context,entity,target}:Props){
  const {workspace,release}=context
  const pin=usePinTarget()
  const focus=useReturnFocus('source-symbols')
  const last=useRef<string|undefined>(undefined)
  const page=useWindow<Row>(['source_symbols',workspace,release,entity??''],async(cursor,signal)=>{
    const request={op:'source_symbols' as const,limit:10,...(entity===undefined?{}:{entity}),
      ...(cursor===undefined?{}:{cursor})}
    const reply=await service.call('query',{workspace,release,request},signal)
    if(signal.aborted)throw new ServiceError('CANCELLED')
    const result=reply.result
    if(reply.workspace!==workspace||reply.release!==release||result.op!=='source_symbols')
      throw new ServiceError('BAD_FRAME')
    checkSourcePage(request,result)
    if(cursor!==undefined&&last.current!==undefined&&result.rows.length&&
      !orderedId(last.current,result.rows[0].site))throw new ServiceError('BAD_FRAME')
    last.current=result.rows.at(-1)?.site
    return {items:result.rows,next_cursor:result.next_cursor,coverage:'complete'}
  },row=>row.site)
  function link(site:string,label:string,id:string){
    if(id===entity)return <span key={id}>{label} {id}</span>
    return <UiButton key={id} {...focus(JSON.stringify([entity,site,label,id]))} onClick={()=>{
      pin('knowledge',id,target)
      navigate({page:'knowledge',context,selection:id})
    }}><MoveRight size={14} aria-hidden/>{label} {id}</UiButton>
  }
  return <section aria-label="静态调用目标">
    {page.rows.map(({site,reference,owner,target:destination,candidates,truncated})=>
      <article className="aux-card" key={site}>
        <p>调用点 {site} · 引用 {reference}{owner!==null&&<> · 调用方 {owner}</>}</p>
        <div className="workspace-line">
          {destination!==null?link(site,'静态目标',destination):<>
            <span>未解析</span>
            {candidates.map(id=>link(site,'候选',id))}
            {truncated&&<small>仅显示部分候选</small>}
          </>}
        </div>
      </article>)}
    {page.failure?<Feedback code={page.failure} retry={page.more}/>:page.busy?
      <Notice>正在读取静态调用…</Notice>:page.cursor?
      <UiButton onClick={page.more}><ChevronDown size={15} aria-hidden/>继续读取静态调用</UiButton>:
      !page.rows.length&&<Notice>暂无静态调用记录</Notice>}
  </section>
}
