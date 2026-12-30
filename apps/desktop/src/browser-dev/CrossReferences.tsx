import {useEffect,useRef,useState} from 'react'
import {useVirtualizer} from '@tanstack/react-virtual'
import {Button} from '@/preview/ui/button'
import {ArrowDownLeft,ArrowUpRight} from 'lucide-react'
import {DocumentCitation} from '../components/kokonutui/ai-citations'
import {validBranch} from '../pages/repositories/sync'
import {gitAddress} from '../api/setup'

type Context={name:string;url?:string|null;branch:string;commit:string;path:string}
export type CrossReferenceTarget={name:string;url?:string;repoId:string;branch:string;commit:string;path:string;line:number;endLine?:number}
type Open=(target:CrossReferenceTarget)=>boolean
let jump:Open|undefined
export function registerCrossReferenceJump(open:Open){
  jump=open
  return ()=>{if(jump===open)jump=undefined}
}

type Link={kind?:'IPC'|'FFI';evidence?:'candidate';symbol?:string;direction:'incoming'|'outgoing';resolved:boolean;name:string;url?:string;repoId?:string;branch?:string;commit:string;path:string;line?:number;endLine?:number;sourceLine:number;reason?:string}
type Result={links:Link[];partial:boolean}
const oid=/^(?:[a-f0-9]{40}|[a-f0-9]{64})$/
function target(link:Link):CrossReferenceTarget|undefined{
  const {name,url,branch,commit,path,repoId,direction}=link
  const line=direction==='incoming'?link.sourceLine:link.line??1
  const endLine=direction==='outgoing'?link.endLine:undefined
  if(link.kind&&(!link.line||!Number.isSafeInteger(link.line)||link.line<1||
    !Number.isSafeInteger(link.sourceLine)||link.sourceLine<1||link.evidence!=='candidate'))return
  if(link.resolved!==true||!repoId||!/^[a-f0-9]{64}$/.test(repoId)||!branch||!validBranch(branch)||
    !name||!oid.test(commit)||!path||path.split('/').some(s=>!s||s==='.'||s==='..')||
    (url!==undefined&&!gitAddress(url))||!Number.isSafeInteger(line)||line<1||
    (endLine!==undefined&&(!Number.isSafeInteger(endLine)||endLine<line)))return
  return {name,repoId,branch,commit,path,line,...(url?{url}:{}),...(endLine?{endLine}:{})}
}
const reasons:Record<string,string>={NO_REPOSITORY:'仓库未绑定',NO_COMMIT:'提交不可用',NO_FILE:'未找到文件',AMBIGUOUS:'多个匹配',NO_PIN:'未指定提交',NO_LINE:'未找到对应行'}

function Related({name,url,branch,commit,path}:Context){
  const key=JSON.stringify({name,branch,commit,path,...(url?{url}:{})})
  const [data,set]=useState<{key:string;result:Result}>()
  const [error,report]=useState('')
  useEffect(()=>{
    const controller=new AbortController()
    report('')
    void fetch('/__triai/related',{method:'POST',headers:{'Content-Type':'application/json','x-triai-dev':'1'},
      credentials:'same-origin',redirect:'error',cache:'no-store',body:key,signal:controller.signal})
      .then(async response=>{
        if(!response.ok)return
        const {result}=await response.json()
        if(!controller.signal.aborted&&Array.isArray(result?.links))set({key,result})
      }).catch(()=>{if(!controller.signal.aborted)set(undefined)})
    return ()=>controller.abort()
  },[key])
  if(data?.key!==key||!data.result.links.length)return null
  return <section aria-label="跨仓引用" className="min-w-0 space-y-2">
    {(['FFI','IPC'] as const).map(kind=>{
      const items=data.result.links.filter(item=>item.kind===kind&&item.evidence==='candidate')
      if(!items.length)return null
      return <div key={kind} className="related-knowledge">
        <h4>{kind} 待核验 · {items.length}</h4>
        {items.map((item,i)=>{
          const dest=target(item)
          if(!dest)return null
          const incoming=item.direction==='incoming'
          const localLine=incoming?item.line:item.sourceLine
          const label=(incoming?'来自 ':'指向 ')+dest.name+' / '+dest.path.split('/').pop()+' · L'+dest.line
          return <div key={i} className="min-w-0">
            <DocumentCitation source={{
              title:name+' · '+branch+' @ '+commit.slice(0,8),
              location:(item.symbol??kind)+' · L'+localLine,
              excerpt:path+' · '+commit,
            }} onOpen={()=>window.dispatchEvent(new CustomEvent('triai:atlas-visit',{detail:{path,line:localLine}}))}/>
            <DocumentCitation source={{
              title:dest.name+' · '+dest.branch+' @ '+dest.commit.slice(0,8),
              location:label,excerpt:dest.path+' · '+dest.commit,
            }} onOpen={()=>{if(!jump?.(dest))report('仓库或分支已变化，请刷新后重试')}}/>
          </div>
        })}
      </div>
    })}
    {(['outgoing','incoming'] as const).map(direction=>{
      const items=data.result.links.filter(item=>!item.kind&&item.direction===direction)
      const Icon=direction==='incoming'?ArrowDownLeft:ArrowUpRight
      if(!items.length)return null
      return <div key={direction} className="related-knowledge">
        <h4><Icon size={14}/>{direction==='incoming'?'被其他仓库引用':'引用其他仓库'} · {items.length}</h4>
        {items.map((item,i)=>{
          const dest=target(item)
          if(!dest)return <span key={i} className="block truncate text-xs text-muted-foreground" title={item.path}>
            {item.name} · {reasons[item.reason??'']??'未绑定'}
          </span>
          const lines='L'+dest.line+(dest.endLine&&dest.endLine!==dest.line?'–'+dest.endLine:'')
          return <DocumentCitation key={i} source={{
            title:dest.name+' · '+dest.branch+' @ '+dest.commit.slice(0,8),
            location:dest.name+' / '+dest.path.split('/').pop()+' · '+lines,
            excerpt:dest.path+' · '+dest.commit,
          }} onOpen={()=>{if(!jump?.(dest))report('仓库或分支已变化，请刷新后重试')}}/>
        })}
      </div>
    })}
    {data.result.partial&&<small>仅显示部分引用</small>}
    {error&&<small role="status">{error}</small>}
  </section>
}
type Location={repo:string;repoId:string;url?:string;branch:string;commit:string;path:string;start:number;end:number;excerpt:string}
type Edge={from:Location;to:Location;kind:string;claim:string;status:'candidate'|'verified'}
type Page={pending:boolean;items:Edge[];total:number}
const kinds:Record<string,string>={layout:'内存布局',ffi:'FFI',ipc:'IPC',call:'函数',type:'类型',protocol:'协议',include:'头文件'}

function destination(point:Location){
  if(!point||typeof point.repo!=='string'||typeof point.path!=='string'||
    typeof point.branch!=='string'||typeof point.repoId!=='string'||typeof point.commit!=='string'||
    typeof point.excerpt!=='string'||!Number.isSafeInteger(point.start)||!Number.isSafeInteger(point.end)||
    (point.url!=null&&typeof point.url!=='string')||/[\\\p{Cc}]/u.test(point.path))return
  return target({name:point.repo,repoId:point.repoId,branch:point.branch,commit:point.commit,url:point.url??undefined,
    path:point.path,line:point.start,endLine:point.end,sourceLine:point.start,resolved:true,direction:'outgoing'})
}

function evidenceGroups(edges:Edge[]){
  const groups=new Map<string,Edge[]>()
  for(const edge of edges){
    const scope=edge.from.repoId===edge.to.repoId?'仓内':'跨仓'
    const heading=(edge.status==='verified'?'已核验':'待核验')+' · '+scope
    const bucket=groups.get(heading)??[]
    bucket.push(edge)
    groups.set(heading,bucket)
  }
  const rows:(string|Edge)[]=[]
  for(const status of ['已核验','待核验'])for(const scope of ['仓内','跨仓']){
    const label=status+' · '+scope
    const items=groups.get(label)
    if(items)rows.push(label,...items)
  }
  return rows
}

export function Discovered({name,commit,path,onOpen}:Context&{onOpen?:Open}){
  const [loaded,ready]=useState(false)
  const [items,setItems]=useState<Edge[]>([])
  const [more,setMore]=useState(false)
  const [offset,seek]=useState(0)
  const [pending,setPending]=useState(false)
  const [failure,setFailure]=useState(false)
  const [attempt,retry]=useState(0)
  const [stale,setStale]=useState(false)
  const frame=useRef<HTMLDivElement>(null)
  const rows=evidenceGroups(items)
  const list=useVirtualizer({
    count:rows.length,getScrollElement:()=>frame.current,overscan:4,
    estimateSize:index=>typeof rows[index]==='string'?28:100,
  })
  const visible=list.getVirtualItems()
  const last=visible.at(-1)?.index??-1
  useEffect(()=>{
    if(more&&last>=rows.length-2&&!failure&&offset!==items.length)seek(items.length)
  },[offset,items.length,last,more,failure,rows.length])
  useEffect(()=>{
    const controller=new AbortController()
    const {signal}=controller
    let timer:number|undefined
    let delay=1000
    const read=async()=>{
      try{
        const response=await fetch('/__triai/evidence',{method:'POST',credentials:'same-origin',
          headers:{'Content-Type':'application/json','x-triai-dev':'1'},signal,cache:'no-store',redirect:'error',
          body:JSON.stringify({op:'discover',repo:name,commit,path,offset,limit:50})})
        if(!response.ok)throw Error()
        const {result}: {result:Page}=await response.json()
        if(signal.aborted)return
        const {total,items:batch}=result
        if(typeof result.pending!=='boolean'||!Number.isSafeInteger(total)||total<0||!Array.isArray(batch)||batch.length>50||
            (!batch.length&&offset<total)||!batch.every(edge=>edge&&
            (edge.status==='verified'||edge.status==='candidate')&&typeof edge.kind==='string'&&typeof edge.claim==='string'&&
            destination(edge.from)&&destination(edge.to)&&[edge.from,edge.to].some(
              p=>p.repo===name&&p.commit===commit&&p.path===path)))throw Error()
        // A published documentation batch can already be browsed while the code batch runs.
        if(result.pending){
          if(!offset)setItems(batch)
          setPending(true)
          timer=window.setTimeout(read,delay)
          delay=Math.min(delay*2,10000)
          return
        }
        ready(true)
        setPending(false)
        setItems(previous=>offset?[...previous,...batch]:batch)
        setMore(offset+batch.length<total)
      }catch{
        if(!signal.aborted){setPending(false);setFailure(true)}
      }
    }
    void read()
    return ()=>{controller.abort();window.clearTimeout(timer)}
  },[name,commit,path,offset,attempt])

  function cite(point:Location){
    const dest=destination(point)!
    const lines='L'+point.start+(point.end===point.start?'':'–'+point.end)
    return <DocumentCitation source={{
      title:point.repo+' · '+point.branch+' @ '+point.commit.slice(0,8)+' / '+point.path,
      location:(point.repo===name?'':point.repo+' / ')+point.path.split('/').pop()+' · '+lines,
      excerpt:point.excerpt,
    }} onOpen={()=>setStale(!(onOpen??jump)?.(dest))}/>
  }
  if(!rows.length&&!pending&&!failure)return onOpen?<small role="status">{loaded?"此文件暂无关联记录":"正在读取关联…"}</small>:null
  return <section aria-label="知识关联" className="min-w-0">
    {!!rows.length&&<div className="related-knowledge" ref={frame} style={{maxHeight:'36vh',display:'block',overflow:'auto'}}>
      <div style={{position:'relative',height:list.getTotalSize()}}>
        {visible.map(({index,key,size,start})=>{
          const row=rows[index]
          const position={position:'absolute' as const,top:start,width:'100%',height:size}
          if(typeof row==='string')return <h4 style={{...position,margin:0}} key={key}>{row}</h4>
          return <div key={key} ref={list.measureElement} data-index={index} style={{...position,height:'auto',paddingBottom:8}}>
            <div className="truncate text-xs" title={row.claim}>{Object.hasOwn(kinds,row.kind)?kinds[row.kind]:row.kind} · {row.claim}</div>
            <div className="flex min-w-0 items-center gap-1"><ArrowUpRight size={13} className="shrink-0" aria-label="起点"/>{cite(row.from)}</div>
            <div className="flex min-w-0 items-center gap-1"><ArrowDownLeft size={13} className="shrink-0" aria-label="目标"/>{cite(row.to)}</div>
          </div>
        })}
      </div>
    </div>}
    {pending&&<small role="status">正在关联…</small>}
    {failure&&<Button type="button" size="xs" variant="ghost" onClick={()=>{setFailure(false);retry(n=>n+1)}}>重新读取关联</Button>}
    {stale&&<small role="status">仓库或分支已变化，请刷新后重试</small>}
  </section>
}

export function CrossReferences(props:Context){
  return <>
    <Discovered key={JSON.stringify([props.name,props.url,props.branch,props.commit,props.path])} {...props}/>
    <Related {...props}/>
  </>
}
export default CrossReferences
