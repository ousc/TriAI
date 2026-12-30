import {useLayoutEffect, useRef, useState} from 'react'
import {CornerDownLeft} from 'lucide-react'
import {Input} from '../../components/ui/Fields'
import {Button} from '../../components/ui/Button'
import {lookup, type Usage, type UsagePin} from './Usages'
import {useRowWindow} from '../useRowWindow'
import './source-search.css'

type Props = {
  value:string
  change:(value:string)=>void
  pin?:UsagePin
  paths:readonly string[]
  visit?:(hit:Usage,symbol:string)=>void
}

export function SourceSearch({value,change,pin,paths,visit}:Props) {
  const symbol=value.trim()
  const allowed=!!pin && !!visit && symbol.length<=256 && /^[$_\p{ID_Start}][$\u200c\u200d\p{ID_Continue}]*$/u.test(symbol)
  const [matches,show]=useState<Usage[]>()
  const [status,report]=useState('')
  const [busy,setBusy]=useState(false)
  const pending=useRef<AbortController|null>(null)
  useLayoutEffect(()=>{
    show(undefined)
    report('')
    setBusy(false)
    return ()=>{
      pending.current?.abort()
      pending.current=null
    }
  },[value,pin?.name,pin?.commit,pin?.branch,pin?.url])
  async function submit(){
    if(!allowed || !pin || pending.current)return
    const request=new AbortController()
    pending.current=request
    setBusy(true)
    show(undefined)
    report('查找中…')
    try {
      const result=await lookup(pin,symbol,request.signal)
      if(request.signal.aborted)return
      const listed=new Set(paths)
      const items=result.items.filter(hit=>listed.has(hit.path))
      const rank=(hit:Usage)=>hit.kind==='declaration' ? (hit.indexed?0:1) : hit.kind==='call'?2:3
      items.sort((a,b)=>rank(a)-rank(b))
      show(items)
      report(result.truncated?'有文件未能检索，仅列出已查到的位置':items.length?'':'未找到符号')
    } catch(e){
      if(!request.signal.aborted)report('查找失败')
    } finally {
      if(pending.current===request){pending.current=null;setBusy(false)}
    }
  }
  const list=useRowWindow(matches??[],46,symbol)
  const label=pin && visit?'查找文件或符号':'搜索文件'
  return <>
    <div className="source-search">
      <Input aria-label={label} placeholder={label} value={value} onChange={e=>change(e.target.value)}
        onKeyDown={e=>{
          if(e.nativeEvent.isComposing)return
          if(e.key==='Escape' && value){e.stopPropagation();change('')}
          if(e.key==='Enter' && allowed){e.preventDefault();void submit()}
        }}/>
      {allowed && <Button type="button" disabled={busy} title="查找符号" aria-label="查找符号"
        onClick={()=>void submit()}><CornerDownLeft size={14}/></Button>}
    </div>
    {(matches?.length || status) ? <div className="source-matches" aria-label="符号位置" {...list.frame}>
      {status && <span role="status">{status}</span>}
      <div style={list.spacer}>{list.rows.map((hit,i)=>{
        const kind=hit.kind==='declaration'?(hit.indexed?'定义':'声明'):hit.kind==='call'?'调用位置':'同名位置'
        return <Button key={list.start+i} data-read-row={list.start+i} type="button" title={hit.path+':'+hit.line+':'+hit.column}
          onClick={()=>visit?.(hit,symbol)}>
          <span>{hit.path.split('/').pop()}</span><small>{kind} · {hit.line}:{hit.column}</small>
        </Button>
      })}</div>
    </div>:null}
  </>
}
