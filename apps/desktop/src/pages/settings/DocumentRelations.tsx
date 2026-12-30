import {useRef,useState} from 'react'
import {BookOpenText,ChevronLeft,ChevronRight} from 'lucide-react'
import {orderedId,ServiceError,type Outputs,type Release,type Service} from '../../api/contracts'
import AISources from '../../components/kokonutui/ai-sources'
import {Disclosure} from '../../components/ui/Disclosure'
import {Button} from '@/preview/ui/button'
import {Notice} from '../../ui/Controls'
import {Feedback} from '../../ui/feedback/Feedback'
import {useWindow} from '../useWindow'

type Row=Extract<Outputs['query']['result'],{op:'document_relations'}>['rows'][number]
const kinds:Record<Row['kind'],string>={
  diagnostic_guard:'约束诊断',clause_implementation:'对应实现',exception_guard:'异常处理',api_declaration:'API 声明',compiler_option:'编译选项',
  interface_contract:'接口约定',generated_call:'隐式调用',intrinsic_mapping:'编译映射',
  runtime_binding:'运行时绑定',list_context:'列表上下文',
  term:'术语',reference:'语法引用',grammar_placeholder:'语法占位符',
  definition_use:'定义与使用',binding:'名称绑定',condition:'适用条件',exception:'例外条款',
}
const states:Record<Row['status'],string>={
  agent_supported:'Agent 找到支持证据',agent_disputed:'Agent 提出异议',static_verified:'已核对源码',excluded:'已排除',
  verified:'已核对',candidate:'待核对',ambiguous:'存在多个匹配',unknown:'证据不足',
}

type Props={service:Service;context:Release}

export function DocumentRelations({service,context}:Props){
  return <section className="aux-card" aria-label="文档关联">
    <h2><BookOpenText aria-hidden/>文档关联</h2>
    <Disclosure key={JSON.stringify([context.workspace,context.release])} lazy
      label={<>查看核对结果 · 版本 <bdi>{context.release}</bdi></>}>
      <Results service={service} context={context}/>
    </Disclosure>
  </section>
}

function Evidence({row}:{row:Row}){
  // The service grants content identities and line numbers, not paths or excerpts.
  const position=(hash:string,line:number)=>hash.slice(0,10)+' · 第 '+line+' 行'
  return <Disclosure lazy className="my-1 text-xs" label={<>
    {position(row.from,row.line)}
    {row.to!==null?' → '+position(row.to,row.target_line):' · 未定位目标'}
  </>}>
    <div className="grid gap-1 py-2 break-all select-text">
      <small>来源文件 SHA-256 · {row.from}</small>
      {row.to!==null&&<small>目标文件 SHA-256 · {row.to}</small>}
      <small>读取轨迹 SHA-256 · {row.trace}</small>
    </div>
  </Disclosure>
}

function Results({service,context}:Props){
  const {workspace,release}=context
  const [index,setIndex]=useState(0)
  const last=useRef<string|undefined>(undefined)
  const pages=useWindow<Row[]>(['document_relations',workspace,release],async(cursor,signal)=>{
    const request={op:'document_relations' as const,limit:8,...(cursor===undefined?{}:{cursor})}
    const reply=await service.call('query',{workspace,release,request},signal)
    if(signal.aborted)throw new ServiceError('CANCELLED')
    const {result}=reply
    if(reply.workspace!==workspace||reply.release!==release||result.op!=='document_relations')
      throw new ServiceError('BAD_FRAME')
    const {rows,next_cursor}=result
    if(cursor!==undefined&&last.current!==undefined&&rows.length&&!orderedId(last.current,rows[0].site))
      throw new ServiceError('BAD_FRAME')
    last.current=rows.at(-1)?.site
    return {items:rows.length?[rows]:[],next_cursor,coverage:'complete'}
  },rows=>rows[0].site)
  const current=Math.min(index,pages.rows.length-1)
  const rows=pages.rows[current]??[]
  const verified=rows.filter(row=>row.status==='verified').length
  const staticVerified=rows.filter(row=>row.status==='static_verified').length
  const excluded=rows.filter(row=>row.status==='excluded').length
  const pending=rows.length-verified-staticVerified-excluded
  const summary=[
    ...(!staticVerified&&!excluded||verified?['已核对 '+verified+' 条']:[]),
    ...(staticVerified?['已核对源码 '+staticVerified+' 条']:[]),
    ...(excluded?['已排除 '+excluded+' 条']:[]),
    '未决 '+pending+' 条',
  ].join(' · ')
  const cached=current+1<pages.rows.length
  function next(){
    setIndex(current+1)
    if(!cached)void pages.more()
  }
  return <>
    {rows.length>0&&<>
      <div className="flex flex-wrap items-center justify-between gap-2 my-3">
        <span role="status">本页{summary}</span>
        <div className="flex items-center gap-2">
          <Button variant="ghost" size="sm" disabled={pages.busy||current===0}
            onClick={()=>setIndex(current-1)}><ChevronLeft/>上一页</Button>
          <span>第 {current+1} 页</span>
          <Button variant="ghost" size="sm" disabled={pages.busy||(!cached&&(!pages.cursor||!!pages.failure))}
            onClick={next}>下一页<ChevronRight/></Button>
        </div>
      </div>
      <AISources label="本页证据" offset={pages.rows.slice(0,current).reduce((n,p)=>n+p.length,0)}
        sources={rows.map(row=>({id:row.site,kind:'document',title:kinds[row.kind]+' · '+states[row.status],
          content:<Evidence row={row}/>}))}/>
    </>}
    {pages.failure?<Feedback code={pages.failure} retry={()=>{
      setIndex(pages.failure==='BAD_CURSOR'?0:pages.rows.length)
      void pages.more()
    }}/>:pages.busy?<Notice>正在读取文档关联…</Notice>:
    !rows.length&&<Notice>这个版本还没有文档关联记录。</Notice>}
  </>
}
