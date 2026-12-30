import {workspaceBrowser} from '@/api/workspaceBrowser'
import {lazy,Suspense,useEffect,useMemo,useRef,useState} from 'react'
import {Link2,BookOpen} from 'lucide-react'
import {DocumentCitation} from '../../components/kokonutui/ai-citations'
import type {FileEntry,Fragment} from './library'
import type {Site} from './usageBody'
import type {UsagePin} from './Usages'
import {isMarkdown,links,position,verify,type Load,type ManualLink,type Span} from './linkStore'
import './related-knowledge.css'

const CrossReferences=workspaceBrowser
  ? lazy(()=>import('../../browser-dev/CrossReferences')) : null

type Props={
  pin:UsagePin;scope:string;file:FileEntry;site?:Site;load:Load;visit:(span:Span)=>void
  references?:Fragment[];jump:(id:string)=>void
}

// The scope of an existing ManualLink includes one repository and one commit.
// A matching filename outside that scope is never an alternate destination.
function related(rows:ManualLink[],file:FileEntry,site?:Site){
  const line=site?.line
  let offset:number|undefined
  if(line && site.column){
    let start=0
    for(let n=1;n<line;n++){
      start=file.md.indexOf('\n',start)+1
      if(!start)return []
    }
    const at=start+site.column-1
    if(file.md.startsWith(site.symbol,at))offset=at
  }
  const edges=[]
  for(const row of rows){
    for(const forward of [true,false]){
      const here=forward?row.from:row.to
      const there=forward?row.to:row.from
      if(here.path!==file.name||here.digest!==file.digest||typeof there.path!=='string'||
        !Number.isSafeInteger(there.start)||!Number.isSafeInteger(there.end))continue
      if(line && (line<here.start||line>here.end))continue
      const at=offset
      if(forward&&at!==undefined&&site&&Array.isArray(row.selections)&&row.selections.length&&
        !row.selections.some(x=>x&&x.from<at+site.symbol.length&&at<x.to))continue
      const direction=row.kind==='关联'?'关联':forward?'引用':'被引用'
      edges.push({id:row.id+String(forward),here,there,direction,origin:row.origin})
    }
  }
  return edges
}

export function RelatedKnowledge({scope,pin,file,site,load,visit,references,jump}:Props){
  const [rows,setRows]=useState<ManualLink[]>([])
  const [error,report]=useState('')
  const life=useRef(0)
  useEffect(()=>{
    const controller=new AbortController()
    let revision=0
    function refresh(event?:Event){
      if(event && (event as CustomEvent<string>).detail!==scope)return
      ++life.current
      const version=++revision
      void links(scope,undefined,controller.signal).then(list=>{
        if(version===revision){setRows(list);report('')}
      }).catch(()=>{if(version===revision)report('关联读取失败')})
    }
    refresh()
    window.addEventListener('triai:source-links',refresh)
    return ()=>{
      ++life.current
      ++revision
      controller.abort()
      window.removeEventListener('triai:source-links',refresh)
    }
  },[scope])
  useEffect(()=>()=>{++life.current},[site?.line,site?.column,site?.symbol])
  const edges=useMemo(()=>related(rows,file,site),[rows,file,site])
  async function follow(here:Span,there:Span){
    const version=++life.current
    report('')
    try{
      await verify(load,here)
      if(version!==life.current)return
      await verify(load,there)
      if(version===life.current)visit(there)
    }catch{if(version===life.current)report('关联需复核')}
  }
  return <>
    {(!!edges.length||error)&&<section className="related-knowledge">
      <h4><Link2 size={14}/>引用与关联 · {edges.length}</h4>
      {error&&<span role="alert">{error}</span>}
      {edges.map(({id,here,there,direction,origin})=><DocumentCitation key={id} source={{
        title:position(there),
        location:(origin==='agent'?'Agent':'人工')+' · '+direction+' · '+(there.path.split('/').pop()??there.path)+' L'+there.start,
        excerpt:(isMarkdown(there.path)?'文档':'源码')+' · '+position(here)+' · '+pin.commit.slice(0,8),
      }} onOpen={()=>void follow(here,there)}/>)}
    </section>}
    {!!references?.length&&<section className="related-knowledge">
      <h4><BookOpen size={14}/>章节引用 · {references.length}</h4>
      {references.map(part=><DocumentCitation key={part.id} source={{
        title:part.name+' · L'+part.line,location:part.title,excerpt:part.snippet,
      }} onOpen={()=>jump(part.id)}/>)}
    </section>}
    {CrossReferences&&pin.branch&&<Suspense fallback={null}>
      <CrossReferences name={pin.name} branch={pin.branch} commit={pin.commit} url={pin.url} path={file.name}/>
    </Suspense>}
  </>
}
