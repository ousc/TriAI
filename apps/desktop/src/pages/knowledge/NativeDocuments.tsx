import {Button as UiButton} from '../../components/ui/Button'
import {Disclosure} from '../../components/ui/Disclosure'
import {useMemo} from 'react'
import {BookOpen,ChevronDown,ClipboardCheck} from 'lucide-react'
import {ServiceError,type Release,type Service} from '../../api/contracts'
import type {Management} from '../../api/repositoryManagement'
import {symbolLocation} from '../../api/publication'
import {DiffPages} from '../../components/kokonutui/ai-diff-review'
import {navigate} from '../../navigation/routes'
import {Field,Notice} from '../../ui/Controls'
import {Feedback} from '../../ui/feedback/Feedback'
import {useReadingFilter,useReturnFocus} from '../reading'
import {usePinned} from '../pinned'
import {useWindow} from '../useWindow'
import type {DocumentRow} from './documentProjection'
import './knowledge.css'

type Props={context:Release;target:string;selection:string;service:Service;symbol?:Management['symbol'];grant?:AbortSignal}
const captions={R56:'提及',R57:'示例',R58:'概念映射',R59:'运行记录',R60:'约束',R61:'主张',R62:'决策理由',
  R63:'文档替代',R64:'待复核',R73:'映射冲突',R75:'引用待复核'}
const statuses={candidate:'候选',published:'已发布',rejected:'已否决'}
const applicable=['不适用','适用','适用范围未知']
function label([relation,a]:DocumentRow['proofs'][number],doc:string){
  switch(relation){
    case 'R56':return '提及实体 '+a[2]
    case 'R57':return '调用实现 '+a[2]
    case 'R58':case 'R73':return '概念 '+a[1]+' · 对象 '+a[2]
    case 'R59':return '主张 '+a[1]+' · 事件 '+a[2]
    case 'R60':return '条款 '+a[3]
    case 'R61':return '主张 '+a[3]+' · 标签 '+a[2]
    case 'R62':return '决定 '+a[2]+' · 方案 '+a[3]+' · 理由 '+a[4]
    case 'R63':return a[1]===doc?'取代文档 '+a[2]:'已被文档 '+a[1]+' 取代'
    case 'R64':return '变更 '+a[0]+' · 主张 '+a[2]
    case 'R75':return '变更 '+a[0]+' · 对象 '+a[2]
  }
}

function Fragment({row,context,changes}:{row:DocumentRow;context:Release;changes:string[]}){
  const remember=useReturnFocus('knowledge.document')
  return <article className="aux-card document-fragment">
    <h3><bdi>{row.name}</bdi> · <bdi>{row.revision}</bdi></h3>
    <p>文档 {row.doc} · 快照 {row.snapshot} · {applicable[row.state]}</p>
    {row.heading&&<p><bdi>{row.heading[1]}</bdi> · #{row.heading[0]}</p>}
    <small>片段 {row.fragment} · 字节 [{row.start}, {row.end})</small>
    <blockquote><DiffPages label="文档原文" text={row.text} type="before"/></blockquote>
    {row.prior&&<p>历史提及 · 快照 {row.prior}</p>}
    <dl>
      {row.proofs.map((proof,index)=>{
        const [relation,args]=proof
        const change=relation==='R64'||relation==='R75'?args[0]:undefined
        return <div className="document-relation" key={index}>
          <dt>{captions[relation]}</dt><dd>{label(proof,row.doc)} · {relation}
            {change&&changes.includes(change)&&<UiButton {...remember(JSON.stringify([row.snapshot,row.fragment,index]))}
              onClick={()=>navigate({page:'review',context,selection:change})}>
              <ClipboardCheck aria-hidden size={15}/>复核变更 {change}</UiButton>}
          </dd>
        </div>
      })}
      {row.candidates.map(([item,claim,status],i)=><div className="document-relation" key={'candidate'+i}>
        <dt>{statuses[status]}</dt><dd>主张 {claim} · 提议 {item}</dd>
      </div>)}
    </dl>
  </article>
}

const kinds=['R56','R57','R58','R60','R62','R73'] as const
type Kind=typeof kinds[number]
// Public relations can be read without a private excerpt. They do not
// establish document ownership or disclose source text.
function Relations({service,context,selection,snapshot,relation}:Props&{snapshot:string;relation:Kind}){
  const {workspace,release}=context
  const args=relation==='R62'?[snapshot,selection,null,null,null,null]:
    relation==='R60'?[snapshot,null,selection,null]:[snapshot,null,selection]
  const page=useWindow<string[]>([workspace,release,snapshot,selection,relation],async(cursor,signal)=>{
    const reply=await service.call('query',{workspace,release,request:{op:'select',relation,args,limit:12,
      ...(cursor===undefined?{}:{cursor})}},signal)
    const result=reply.result
    if(reply.release!==release||reply.workspace!==workspace||result.op!=='select'||
      result.rows.some(row=>row.length!==args.length||row.some((v,i)=>args[i]!==null&&args[i]!==v)))
      throw new ServiceError('BAD_FRAME')
    return {items:result.rows,next_cursor:result.next_cursor,coverage:'complete'}
  },row=>JSON.stringify(row))
  if(page.failure)return <Feedback code={page.failure} retry={page.more}/>
  return <>
    {page.rows.map(row=><p key={JSON.stringify(row)}>
      {relation!=='R58'&&relation!=='R73'&&'片段 '+(relation==='R62'?row[5]:row[1])+' · '}
      {label([relation,row],'')} · {relation}
    </p>)}
    {page.busy?<Notice>正在核对关系…</Notice>:page.cursor?
      <UiButton onClick={page.more}><ChevronDown size={15} aria-hidden/>更多记录</UiButton>:
      !page.rows.length&&<Notice>未查到{captions[relation]}记录</Notice>}
  </>
}

function Detail(props:Props){
  const {service,context,selection,target,symbol,grant}=props
  const key=JSON.stringify([context.workspace,context.release,target,selection])
  const [snapshot,choose]=useReadingFilter('doc.snapshot.'+key,'')
  const [relation,select]=useReadingFilter<Kind>('doc.relation.'+key,'R56')
  const read=useMemo(()=>async(scope:Release,signal:AbortSignal)=>{
    const info=await service.call('context',scope,signal)
    if(info.workspace!==scope.workspace||info.release!==scope.release||!info.targets.includes(target))
      throw new ServiceError('BAD_FRAME')
    const rows:DocumentRow[]=[]
    if(symbol&&grant&&!grant.aborted){
      try{
        const res=await symbol({...scope,symbol:selection},signal)
        if(signal.aborted||grant.aborted)throw new ServiceError('CANCELLED')
        if(res.release!==scope.release)throw new ServiceError('BAD_FRAME')
        const seen=new Set<string>()
        for(const b of symbolLocation(res.location).bindings??[]){
          if(b.target!==target)continue
          for(const row of b.documents){
            if(row.proofs.some(([r,a])=>r==='R62'?a[1]!==selection:
              ['R56','R57','R58','R60','R73','R75'].includes(r)&&a[2]!==selection))
              throw new ServiceError('BAD_FRAME')
            const identity=JSON.stringify(row)
            if(!seen.has(identity))rows.push(row)
            seen.add(identity)
          }
        }
      }catch(error){
        if(!(error instanceof ServiceError&&['BAD_QUERY','BAD_SOURCE'].includes(error.code)))throw error
      }
    }
    return {...scope,rows,changes:info.changes,snapshots:[...new Set([...info.snapshots,...rows.map(r=>r.snapshot)])]}
  },[service,target,selection,symbol,grant])
  const {data,failure,reload}=usePinned(context,read)
  if(data===false)return <Feedback code={failure??'UNAVAILABLE'} retry={reload}/>
  if(!data)return <Notice>正在读取关联文档…</Notice>
  const active=data.snapshots.includes(snapshot)?snapshot:data.snapshots.length===1?data.snapshots[0]:''
  const rows=data.rows.filter(row=>!active||row.snapshot===active)
  return <div className="aux">
    <div className="workspace-line">
      <Field label="文档适用快照" value={active} onValueChange={nextValue=>choose(nextValue)}>
        {data.snapshots.length!==1&&<Field.Option value="">全部已核验片段</Field.Option>}
        {data.snapshots.map(id=><Field.Option key={id}>{id}</Field.Option>)}
      </Field>
      {active&&<Field label="发布关系" value={relation} onValueChange={nextValue=>select(nextValue as Kind)}>
        {kinds.map(r=><Field.Option key={r} value={r}>{captions[r]}</Field.Option>)}
      </Field>}
    </div>
    {active&&<Relations {...props} snapshot={active} relation={relation} key={active+':'+relation}/>}
    {rows.map((row,i)=><Fragment key={JSON.stringify([row.snapshot,row.fragment,i])}
      row={row} changes={data.changes} context={context}/>)}
    {!rows.length&&<Notice>暂无可核验的文档原文</Notice>}
  </div>
}

export function NativeDocuments(props:Props){
  const [open,setOpen]=useReadingFilter('doc.open.'+JSON.stringify([props.target,props.selection]),false)
  return <Disclosure open={open} onOpenChange={setOpen} label={<><BookOpen size={16} aria-hidden/>关联文档</>}>
    {open&&<Detail {...props}/>}
  </Disclosure>
}
