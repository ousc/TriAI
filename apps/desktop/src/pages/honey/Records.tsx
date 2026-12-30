import {Button as UiButton} from '../../components/ui/Button'
import {useState} from 'react'
import {ChevronDown,ChevronUp,FileSearch} from 'lucide-react'
import {ServiceError,type Release,type Service} from '../../api/contracts'
import {Notice} from '../../ui/Controls'
import {Feedback} from '../../ui/feedback/Feedback'
import {useWindow} from '../useWindow'
import type {Detail} from './knowledge'

type Selection=Release&{service:Service;rule:'R42'|'R44'|'R45';args:(string|null)[];label:string}
function Results({workspace,release,service,rule,args,label}:Selection){
  const slot=args.indexOf(null)
  const page=useWindow<string>(['honey-records',workspace,release,rule,JSON.stringify(args)],async(cursor,signal)=>{
    const reply=await service.call('query',{workspace,release,request:{
      op:'select',relation:rule,args,limit:20,...(cursor?{cursor}:{}),
    }},signal)
    const {result}=reply
    if(reply.workspace!==workspace||reply.release!==release||result.op!=='select'||
       result.rows.some(row=>row.length!==args.length||row.some((id,i)=>
         i===slot?!/^(0|[1-9]\d*)$/.test(id):id!==args[i])))throw new ServiceError('BAD_FRAME')
    return {items:result.rows.map(row=>row[slot]),next_cursor:result.next_cursor,coverage:'complete'}
  },id=>id)
  if(page.failure)return <Feedback code={page.failure} retry={page.more}/>
  return <>
    {page.rows.length>0&&<ul aria-label={label}>{page.rows.map(id=><li key={id}>
      {rule}({args.map(arg=>arg??id).join(', ')})
    </li>)}</ul>}
    {page.busy?<Notice>读取中…</Notice>:page.cursor?
      <UiButton onClick={page.more}><ChevronDown aria-hidden/>更多记录</UiButton>:
      !page.rows.length&&<Notice>未返回记录</Notice>}
  </>
}
function Records(props:Selection){
  const [open,set]=useState(false)
  return <div className="aux-card">
    <UiButton type="button" aria-expanded={open} onClick={()=>set(!open)}>
      <FileSearch aria-hidden/>{props.label}{open?<ChevronUp aria-hidden/>:<ChevronDown aria-hidden/>}
    </UiButton>
    {open&&<Results {...props}/>}
  </div>
}
export function Related({context,detail}:{context:Release;detail:Detail}){
  const {service,claim,query}=detail
  if(query!==undefined)return <Records {...context} service={service} rule="R44" args={[query,null]} label="实际读取依赖"/>
  if(!claim)return null
  const {snap,id}=claim
  return <>
    <h2>可见陈述</h2>
    <small>按时间筛选，适用性见上方裁定。</small>
    <div className="aux-split">
      <Records {...context} service={service} rule="R42" args={[snap,null,id,'1']} label="正向陈述"/>
      <Records {...context} service={service} rule="R42" args={[snap,null,id,'0']} label="反向陈述"/>
    </div>
    <Records {...context} service={service} rule="R45" args={[snap,null,id]} label="前提已满足的规则"/>
  </>
}
