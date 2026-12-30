import {useEffect,useState,useMemo,useRef} from 'react'
import {DocumentCitation} from '../../components/kokonutui/ai-citations'
import {Button} from '../../components/ui/Button'
import {loadAtlasLinks,type AtlasLink} from '../../api/atlasData'
import type {FileEntry} from './library'
import {anchor,extract,verify,type Load,type Span,type ManualLink} from './linkStore'
import type {UsagePin} from './Usages'
import {sourceIndex,type Citation,type OpenSource} from './inlineSources'
import './inline-citations.css'

const empty=new Map<number,Citation[]>()
export function useInlineSources(pin:UsagePin|undefined,file:FileEntry|undefined,local:ManualLink[]){
  const {name,commit,branch,url,workspace,repository}=pin??{}
  const path=file?.name
  const key=JSON.stringify([name,commit,branch,url,workspace,repository,path,file?.digest])
  const [result,set]=useState<{key:string;rows:AtlasLink[];failed?:boolean}>()
  const [revision,update]=useState(0)
  useEffect(()=>{
    const refresh=()=>update(n=>n+1)
    window.addEventListener('triai:build-links',refresh)
    window.addEventListener('triai:atlas-ready',refresh)
    return ()=>{
      window.removeEventListener('triai:build-links',refresh)
      window.removeEventListener('triai:atlas-ready',refresh)
    }
  },[])
  useEffect(()=>{
    if(!name||!commit||!path)return
    const controller=new AbortController()
    const signal=controller.signal
    void loadAtlasLinks({repo:name,commit,path,branch,url,workspace,repository,signal})
      .then(rows=>{if(!signal.aborted)set({key,rows})})
      .catch(()=>{if(!signal.aborted)set({key,rows:[],failed:true})})
    return ()=>controller.abort()
  },[key,revision])
  const data=result?.key===key?result:undefined
  const sources=useMemo(()=>name&&commit&&file?sourceIndex({name,commit},file,data?.rows??[],local):empty,
    [key,file?.md,data,local])
  return {sources,failed:data?.failed}
}

export type Jump={load:Load;open:(path:string,span:Span)=>void;cross?:OpenSource}
export function InlineCitations({items,jump}:{items:Citation[];jump:Jump}){
  const [open,select]=useState<Citation>()
  const [more,toggle]=useState(false)
  const [notice,report]=useState('')
  const [quote,setQuote]=useState('')
  const ticket=useRef(0)
  useEffect(()=>()=>{ticket.current++},[items])
  const active=open&&items.includes(open)?open:undefined
  const checked=items.filter(row=>!row.candidate)
  const pending=items.filter(row=>row.candidate)
  const hidden=Math.max(0,checked.length-3)
  function choose(row?:Citation){
    const serial=++ticket.current
    report('')
    setQuote('')
    if(!row||active===row){select(undefined);return}
    select(row)
    if(row.local){
      const {here,there}=row.local
      void (async()=>{
        await verify(jump.load,here)
        const file=await jump.load(there.path)
        await verify(async()=>file,there)
        if(ticket.current===serial)setQuote(extract(file,there.start,there.end))
      })().catch(()=>{if(ticket.current===serial)report('来源内容已变化，请重新核对')})
    }
  }
  async function follow(row:Citation){
    const serial=++ticket.current
    const {here,there}=row
    try{
      if(here.repo!==there.repo||here.commit!==there.commit){
        if(!jump.cross?.({repo:there.repo,commit:there.commit,path:there.path,line:there.line,endLine:there.end}))
          report('工作区中找不到这个版本')
        return
      }
      const file=await jump.load(there.path)
      if(file.name!==there.path)throw Error()
      if(row.local)await verify(async()=>file,row.local.there)
      else if(!there.text?.trim()||!extract(file,there.line,there.end).replace(/\r\n/g,'\n')
        .includes(there.text.replace(/\r\n/g,'\n').trim()))throw Error()
      const span=await anchor(file,there.line,there.end)
      if(serial===ticket.current)jump.open(there.path,span)
    }catch{if(serial===ticket.current)report('无法定位这段原文，请核对来源版本')}
  }
  function chip(row:Citation,index:number){
    const {there,claim,incoming,candidate}=row
    const location=(incoming?'← ':'')+there.path.split('/').pop()+':'+there.line
    return <DocumentCitation key={index} source={{location,
      title:(candidate?'待核对 · ':'')+claim,
      excerpt:there.repo+' / '+there.path+' @ '+there.commit.slice(0,10)+'\n'+there.text.slice(0,420),
    }} onOpen={()=>choose(row)}/>
  }
  return <span className="inline-sources">
    {(more?checked:checked.slice(0,3)).map(chip)}
    {(hidden>0||pending.length>0)&&<Button className="source-more" aria-expanded={more} onClick={()=>{toggle(!more);choose()}}>
      {more?'收起':[hidden?'另 '+hidden+' 处来源':'',pending.length?pending.length+' 处待核对':''].filter(Boolean).join(' · ')}
    </Button>}
    {more&&!!pending.length&&<span className="source-pending">待核对 {pending.map(chip)}</span>}
    {active&&<span className="source-evidence">
      <Button aria-label="关闭来源" onClick={()=>choose()}>×</Button>
      <strong>{active.candidate?'待核对 · ':''}{active.claim||active.kind}</strong>
      <span title={active.there.commit}>{active.there.repo} / {active.there.path} · L{active.there.line}
        {active.there.end>active.there.line?'–'+active.there.end:''} · {active.there.commit.slice(0,10)}</span>
      <span className="source-quote">{active.local?quote:active.there.text}</span>
      {notice?<span role="status">{notice}</span>:<Button disabled={!!active.local&&!quote} onClick={()=>void follow(active)}>查看原文</Button>}
    </span>}
  </span>
}
