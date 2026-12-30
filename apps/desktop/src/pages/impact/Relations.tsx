import {Button as UiButton} from '../../components/ui/Button'
import {useLayoutEffect,useRef,useState} from 'react'
import {ServiceError,type Release,type Service,type ErrorCode} from '../../api/contracts'
import {Feedback} from '../../ui/feedback/Feedback'
import {navigate} from '../../navigation/routes'
import {same} from '../pinned'
import {useReturnFocus} from '../reading'
import {useWindow} from '../useWindow'

export type Scope={service:Service;scope:Release}
const width={R11:3,R35:2,R37:3,R41:2,R48:3,R49:4,R51:3,R52:2,R60:4,R64:3,R70:2,R71:4,R72:3,R83:3,R84:2,R85:2}
type Relation=keyof typeof width
export const natural=(s:string)=>/^(0|[1-9][0-9]*)$/.test(s)
export const digest=(s:string)=>/^[0-9a-f]{64}$/.test(s)
export const bad=():never=>{throw new ServiceError('BAD_FRAME')}

export function useRows({service,scope}:Scope,relation:Relation,filter:string|(string|null)[]){
  const args=typeof filter==='string'?Array.from({length:width[relation]},(_,i)=>i===0?filter:null):filter
  return useWindow<string[]>([scope.workspace,scope.release,relation,JSON.stringify(args)],async(cursor,signal)=>{
    const reply=await service.call('query',{...scope,request:{op:'select',relation,args,limit:20,
      ...(cursor===undefined?{}:{cursor})}},signal)
    const page=reply.result
    if(!same(scope,reply)||page.op!=='select'||page.rows.some(row=>row.length!==args.length||
      row.some((v,i)=>!natural(v)||args[i]!==null&&args[i]!==v))||page.next_cursor!==null&&!page.rows.length)return bad()
    if(relation==='R48'&&(page.next_cursor!==null||page.rows.length>1))return bad()
    return {items:page.rows,next_cursor:page.next_cursor,coverage:'complete'}
  },row=>JSON.stringify(row))
}

export function More({page,label}:{page:Pick<ReturnType<typeof useWindow>,'busy'|'cancel'|'failure'|'more'|'cursor'>;label:string}){
  if(page.busy)return <UiButton onClick={page.cancel}>取消读取{label}</UiButton>
  if(page.failure)return <div>{label}<Feedback code={page.failure} retry={page.more}/></div>
  return page.cursor?<UiButton onClick={page.more}>更多{label}</UiButton>:null
}

export function Evidence({service,scope,relation,args,label='查看蜜'}:Scope&{relation:Relation;args:string[];label?:string}){
  const pending=useRef<AbortController|null>(null)
  const [failed,fail]=useState<ErrorCode>()
  const [busy,setBusy]=useState(false)
  const focus=useReturnFocus('impact.reason')
  useLayoutEffect(()=>()=>pending.current?.abort(),[service])
  async function open(){
    if(pending.current)return
    const request=new AbortController()
    pending.current=request
    setBusy(true)
    fail(undefined)
    try{
      const reply=await service.call('explain',{...scope,subject:{relation,args},view:'summary'},request.signal)
      if(request.signal.aborted)return
      const result=reply.result
      if(!same(scope,reply)||reply.rule_version!=='triai/1'||result.view!=='summary'||!result.member||
        result.relation!==relation||JSON.stringify(result.args)!==JSON.stringify(args)||!digest(result.honey_id))return bad()
      navigate({page:'honey',context:scope,selection:result.honey_id})
    }catch(e){
      if(!request.signal.aborted)fail(e instanceof ServiceError?e.code:'UNAVAILABLE')
    }finally{
      pending.current=null
      if(!request.signal.aborted)setBusy(false)
    }
  }
  return failed?<Feedback code={failed} retry={open}/>:
    <UiButton {...focus(JSON.stringify([relation,args]))} disabled={busy} onClick={open}>{busy?'核对中…':label}</UiButton>
}
