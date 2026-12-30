import {Button as UiButton} from '../../components/ui/Button'
import { Checkbox } from '../../components/ui/Fields'
import {useId,useLayoutEffect,useRef,useState} from 'react'
import {ChevronDown,Droplet,X} from 'lucide-react'
import {ServiceError,type ErrorCode,type Release,type Service} from '../../api/contracts'
import AIDiffReview,{type DiffLine} from '../../components/kokonutui/ai-diff-review'
import {composing} from '../../navigation/keyboard'
import {Field,Notice} from '../../ui/Controls'
import {Feedback} from '../../ui/feedback/Feedback'
import {useWindow} from '../useWindow'

// Relation arguments are local to each package. Group only within a column.
// Pair-level conclusions come from the independently authorized compare call.
const projections={
  R01:['仓库','当前提交',1,['工作区','仓库','修订']],
  R11:['符号','声明引用',1,['构建目标','声明','引用']],
  R14:['符号','函数调用点',1,['构建目标','函数','调用点']],
  R18:['符号','派发实现',2,['构建目标','调用点','实现']],
  R48:['关系','比较清单',0,['变更','基线快照','目标快照']],
  R51:['关系','主张变化',0,['变更','主张','状态']],
  R54:['关系','变化依据',0,['变更','主张','依据']],
} as const
type Rule=keyof typeof projections
const changes:Record<string,DiffLine>={
  '0':{type:'remove',text:'撤回'},'1':{type:'add',text:'新增'},'2':{type:'change',text:'依据变更'},
}
type Column=Release&{service:Service;side:'基线'|'目标';rule:Rule}

type EvidenceProps={args:string[]}&Omit<Column,'rule'>&(
  {rule:Rule;expectedHoney?:never}|{rule:'R04';expectedHoney:string}
)
export function Evidence({workspace,release,service,side,rule,args,expectedHoney}:EvidenceProps){
  const [receipt,setReceipt]=useState<{honey:string;version:string}|ErrorCode|'loading'>()
  const request=useRef<AbortController|null>(null)
  const panel=useId()
  const button=useRef<HTMLButtonElement>(null)
  function cancel(){
    const active=request.current
    request.current=null
    active?.abort()
  }
  useLayoutEffect(()=>cancel,[])
  function close(){cancel();setReceipt(undefined);button.current?.focus()}
  async function read(){
    if(request.current)return
    const active=new AbortController()
    request.current=active
    setReceipt('loading')
    try{
      const reply=await service.call('explain',{workspace,release,subject:{relation:rule,args},view:'summary'},active.signal)
      if(active.signal.aborted)return
      const result=reply.result
      if(reply.workspace!==workspace||reply.release!==release||reply.rule_version!=='triai/1'||
         result.view!=='summary'||!result.member||result.relation!==rule||!result.honey_id||
         (rule==='R04'&&result.honey_id!==expectedHoney)||
         JSON.stringify(result.args)!==JSON.stringify(args))throw new ServiceError('BAD_FRAME')
      setReceipt({honey:result.honey_id,version:reply.rule_version})
    }catch(error){
      if(!active.signal.aborted)setReceipt(error instanceof ServiceError?error.code:'UNAVAILABLE')
    }finally{
      if(active===request.current)request.current=null
    }
  }
  const [,label,index,fields]=rule==='R04'?['关系','位置蜜',-1,['文件','位置']] as const:projections[rule]
  const columns=fields.map((field,i)=>i===index||rule==='R51'&&i===2?'':field+' '+args[i]).filter(Boolean)
  const line:DiffLine=rule==='R51'?changes[args[2]]:{type:'context',text:label}
  return <div className="aux-line" onKeyDown={event=>{
    if(composing(event.nativeEvent)){
      if(event.key==='Enter'||event.key===' ')event.preventDefault()
      return
    }
    if(event.key==='Escape'&&receipt){event.preventDefault();close()}
  }}>
    <UiButton ref={button} type="button" data-call-toggle={rule==='R04'?true:undefined}
      aria-expanded={!!receipt} aria-controls={receipt?panel:undefined}
      aria-label={[side,release,rule,args.join(', '),line.text,receipt?'收起蜜':'查看蜜'].join(' · ')}
      onClick={()=>receipt?close():void read()}>
      <Droplet aria-hidden="true"/><AIDiffReview {...line}/>{columns.join(' · ')}
    </UiButton>
    {receipt&&<div id={panel} className="aux-card" aria-live="polite">
      {receipt==='loading'?<Notice>读取蜜…</Notice>:typeof receipt==='string'?
        <Feedback code={receipt} retry={()=>void read()}/>:<>
          <p>{side} · {release} · {receipt.version}</p>
          <p>{rule}({args.join(', ')}) · 关系成立</p>
          <p className="reader-honey-id">蜜 {receipt.honey}</p>
        </>}
    </div>}
  </div>
}

function RelationColumn(props:Column){
  const {workspace,release,side,rule,service}=props
  const [,label,index,fields]=projections[rule]
  const page=useWindow<string[]>(['comparison',workspace,release,rule],async(cursor,signal)=>{
    const {result,...scope}=await service.call('query',{workspace,release,request:{
      op:'select',relation:rule,args:[null,null,null],limit:20,...(cursor===undefined?{}:{cursor}),
    }},signal)
    if(scope.workspace!==workspace||scope.release!==release||result.op!=='select'||
      result.rows.some(row=>row.length!==3||row.some(id=>!/^(0|[1-9][0-9]*)$/.test(id))||
        rule==='R51'&&!Object.hasOwn(changes,row[2])))throw new ServiceError('BAD_FRAME')
    return {items:result.rows,next_cursor:result.next_cursor,coverage:'complete'}
  },row=>JSON.stringify(row))
  const groups=new Map<string,string[][]>()
  for(const row of page.rows){
    const id=row[index]
    const bucket=groups.get(id)
    if(bucket)bucket.push(row)
    else groups.set(id,[row])
  }
  return <section aria-label={side+' · '+release+' · '+label}>
    <h3><AIDiffReview type={side==='基线'?'before':'after'} text={side+' · '+release}/></h3>
    {Array.from(groups,([id,rows])=><div key={id}>
      <h4>{fields[index]} {id}</h4>
      {rows.map(args=><Evidence key={JSON.stringify(args)} {...props} args={args}/>)}
    </div>)}
    {page.busy?<div className="aux-line"><Notice>正在读取{side}…</Notice>
      <UiButton onClick={page.cancel}><X aria-hidden/>取消读取</UiButton></div>:
      page.failure?<Feedback code={page.failure} retry={page.more}/>:
      page.cursor?<UiButton onClick={page.more}><ChevronDown aria-hidden/>更多{side}记录</UiButton>:
      !page.rows.length&&<Notice>未收录 · {label}</Notice>}
  </section>
}

export function ReleaseMatrix({workspace,left,right,service}:{workspace:string;left:string;right:string;service:Service}){
  const [rule,choose]=useState<Rule>('R01')
  const [changesOnly,filter]=useState(false)
  const selected=changesOnly?'R51':rule
  return <section className="aux" aria-label="各发布收录的关系">
    <h3>各发布收录的关系</h3>
    <div className="workspace-line">
      <Field label="按关系分组" value={selected} disabled={changesOnly}
        onValueChange={nextValue=>choose(nextValue as Rule)}>
        {['仓库','符号','关系'].map(group=><Field.Group key={group} label={group}>
          {Object.entries(projections).filter(([,row])=>row[0]===group).map(([id,[,label]])=>
            <Field.Option key={id} value={id}>{label} · {id}</Field.Option>)}
        </Field.Group>)}
      </Field>
      <label><Checkbox checked={changesOnly} onCheckedChange={filter}/>仅看变化</label>
    </div>
    <div className="aux-split">
      <RelationColumn key={JSON.stringify([workspace,left,selected,'left'])} side="基线" workspace={workspace} release={left} service={service} rule={selected}/>
      <RelationColumn key={JSON.stringify([workspace,right,selected,'right'])} side="目标" workspace={workspace} release={right} service={service} rule={selected}/>
    </div>
    <h3>两版差异</h3>
  </section>
}
