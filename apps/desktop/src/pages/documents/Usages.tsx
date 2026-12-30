import {workspaceBrowser} from '@/api/workspaceBrowser'
import type {FileEntry} from './library'
import type {Load} from './linkStore'
import {treeBodies} from './treeBodies'
import {bodies,downstream as lookupCalls,type Site} from './usageBody'
import { useLayoutEffect, useMemo, useRef, useState, type ReactNode } from 'react'
import { ArrowLeft, Box, Braces, ChevronDown, ChevronUp, X, GitFork, ListTree, ListOrdered, Search, SquareFunction, Type, Waypoints } from 'lucide-react'
import { Input } from '@/preview/ui/input'
import { Button as Action } from '@/preview/ui/button'
import { useRowWindow } from '../useRowWindow'
import { outline, fileOutline } from './outline'
import { StructureRelations } from './StructureRelations'
import {useVirtualizer} from '@tanstack/react-virtual'
import AISources from '@/components/kokonutui/ai-sources'
import { DocumentCitation } from '@/components/kokonutui/ai-citations'
import {filterCppUsages} from './cppUsages'
import {refineNavigation} from './navigationIndex'
import './usages.css'

export type UsagePin = {name: string; commit: string; branch?: string; url?: string; workspace?:string; repository?:string}
const labels = {declaration: '声明', call: '使用位置', occurrence: '引用位置'}
export type Usage = {owner?:string; indexed?:boolean; path: string; line: number; column: number; text: string; kind: keyof typeof labels}
export type Result = {items: Usage[]; truncated: boolean}

async function query({name, commit, branch, url}: UsagePin, symbol: string, signal: AbortSignal,cursor?:string|number):Promise<unknown> {
  const args = {name, commit, branch, symbol,cursor}
  const native = (window as Window & {
    __TAURI_INTERNALS__?: {invoke: (op: string, args: object) => Promise<unknown>}
  }).__TAURI_INTERNALS__
  if (native) return native.invoke('triai_usages', args)
  if (!workspaceBrowser) throw Error('UNAVAILABLE')
  const response = await fetch('/__triai/usages', {
    method: 'POST', signal,
    headers: {'Content-Type':'application/json','x-triai-dev':'1'},
    body: JSON.stringify({...args, url}),
  })
  const data = await response.json()
  if (!response.ok || data?.error) throw Error(data?.error || 'UNAVAILABLE')
  return data.result
}

export async function lookup(pin:UsagePin,symbol:string,signal:AbortSignal):Promise<Result>{
  const result:Result={truncated:false,items:[]}
  const seen=new Set<string|number>()
  let cursor:string|number|undefined
  do{
    const r=await query(pin,symbol,signal,cursor) as Result&{next?:string|number}
    signal.throwIfAborted()
    if(!Array.isArray(r?.items)||typeof r.truncated!=='boolean'||!r.items.every(hit=>
      hit && typeof hit.path==='string' && typeof hit.text==='string' &&
      Number.isSafeInteger(hit.line) && hit.line>0 && Number.isSafeInteger(hit.column) &&
      hit.column>0 && typeof hit.kind==='string' && Object.hasOwn(labels,hit.kind)
    ))throw Error('BAD_FRAME')
    for(const {path,line,column,kind,text,indexed} of r.items)
      result.items.push({path,line,column,kind,text,indexed:indexed===true})
    result.truncated ||= r.truncated
    cursor=r.next
    if(cursor!==undefined){
      if(seen.has(cursor)||!(typeof cursor==='string'&&cursor.length>0||Number.isSafeInteger(cursor)))throw Error('BAD_FRAME')
      seen.add(cursor)
    }
  }while(cursor!==undefined)
  const refined=await refineNavigation(pin,symbol,result,signal).catch(()=>result)
  signal.throwIfAborted()
  return refined
}

async function fileBodies(file:FileEntry){
  return await treeBodies(file)??bodies(file)
}

// Resolve only the exact call token inside one lexical body.
function owners(rows:ReturnType<typeof bodies>,symbol:string){
  const found=new Map<string,string|undefined>()
  for(const {head,calls} of rows)for(const call of calls){
    if(call.symbol!==symbol)continue
    const key=call.line+':'+call.column
    found.set(key,found.has(key)?undefined:head.name)
  }
  return found
}

async function resolveOwners(result:Result,symbol:string,file:FileEntry|undefined,rows:ReturnType<typeof bodies>,
  load:Load|undefined,signal:AbortSignal,publish:(value:Result)=>void){
  const byFile=new Map<string,number[]>()
  const items:Usage[]=result.items.map((hit,index)=>{
    if(hit.kind==='call'){
      const group=byFile.get(hit.path)??[]
      group.push(index)
      byFile.set(hit.path,group)
    }
    return hit
  })
  function attach(path:string,parsed:ReturnType<typeof bodies>){
    const names=owners(parsed,symbol)
    for(const index of byFile.get(path)??[]){
      const hit=items[index]
      const owner=names.get(hit.line+':'+hit.column)
      if(owner)items[index]={...hit,owner}
    }
  }
  if(file && byFile.has(file.name)){
    attach(file.name,rows)
    byFile.delete(file.name)
  }
  const emit=()=>publish({...result,items:items.slice()})
  emit()
  if(!load||!byFile.size)return
  // The viewer checks paths against its pinned tree. Read each file once and
  // keep the original location if the source is unavailable or ambiguous.
  const queue=byFile.keys()
  let completed=0
  async function worker(read:Load){
    while(!signal.aborted){
      const next=queue.next()
      if(next.done)return
      try{
        const entry=await read(next.value)
        if(signal.aborted)return
        if(entry.name===next.value){
          const parsed=await fileBodies(entry)
          if(signal.aborted)return
          attach(entry.name,parsed)
        }
      }catch{if(signal.aborted)return}
      if(++completed%8===0)emit()
    }
  }
  await Promise.all(Array.from({length:Math.min(3,byFile.size)},()=>worker(load)))
  if(!signal.aborted&&completed%8)emit()
}

export function defaultSymbol(text:string, at?:number, path='source.cpp') {
  if (!at) return
  const hit=outline(path,text).filter(entry=>entry.line===at)
  if(hit.length!==1)return
  const {name:symbol,line,column}=hit[0]
  return {symbol,line,column}
}

const kinds:Record<string,typeof Box>={'类':Box,'结构体':Box,'接口':Waypoints,'方法':Braces,'函数':SquareFunction,'枚举':ListOrdered,'类型':Type}

function Close({onClose}:{onClose?:()=>void}){
  return onClose?<Action type="button" variant="ghost" size="icon-xs" className="usage-close" aria-label="关闭符号面板" title="关闭符号面板" onClick={onClose}><X/></Action>:null
}

function Outline({file,choose,related,onClose}:{file:FileEntry;onClose?:()=>void;related?:ReactNode;choose:(site:Required<Site>)=>void}){
  const [query,search]=useState('')
  const entries=useMemo(()=>fileOutline(file),[file])
  const lines=useMemo(()=>file.md.split(/\r?\n/),[file])
  const filter=query.trim().toLowerCase()
  const matches=useMemo(()=>filter ? entries.filter(row=>
    row.name.toLowerCase().includes(filter) || row.kind.includes(filter) || 'l'+row.line===filter
  ):entries,[entries,filter])
  const list=useRowWindow(matches,28,filter)
  return <aside className="source-usages source-outline" aria-label="符号大纲">
    <div className="usage-title"><ListTree size={15}/><strong>符号大纲</strong><small>{matches.length}</small><Close onClose={onClose}/></div>
    <div className="outline-filter">
      <Search size={14} aria-hidden/>
      <Input placeholder="搜索符号" aria-label="搜索符号" value={query}
        onChange={e=>search(e.target.value)}
        onKeyDown={e=>{
          if(e.nativeEvent.isComposing)return
          if(e.key==='Escape'&&query){e.stopPropagation();search('')}
          if(e.key==='ArrowDown'&&matches.length){e.preventDefault();list.focus(0,'')}
          if(e.key==='Enter'&&matches.length===1){
            const {name:symbol,line,column}=matches[0]
            e.preventDefault()
            choose({symbol,line,column})
          }
        }}/>
    </div>
    {!matches.length&&<span role="status">{filter?'未找到符号':'暂无符号'}</span>}
    <div className="usage-list" {...list.frame}>
      <div style={list.spacer}>
        {list.rows.map(({name:symbol,kind,line,column},i)=>{
          const Icon=kinds[kind]??Braces
          const index=list.start+i
          return <Action key={line+':'+column+':'+symbol} type="button" size="sm" variant="ghost"
            data-read-row={index} data-read-index={index} aria-label={kind+' '+symbol+' L'+line}
            title={kind+' · '+line+':'+column+'\n'+(lines[line-1]?.trim().slice(0,300)??symbol)}
            onKeyDown={e=>{
              if(e.key!=='ArrowDown'&&e.key!=='ArrowUp')return
              e.preventDefault()
              list.focus(index+(e.key==='ArrowDown'?1:-1),'')
            }}
            onClick={()=>choose({symbol,line,column})}>
            <Icon size={14} aria-hidden/><span>{symbol}</span><small>L{line}</small>
          </Action>
        })}
      </div>
    </div>
    {related}
  </aside>
}

function role(hit:Usage){
  if(hit.kind==='declaration')return hit.indexed?'定义':'声明'
  return hit.owner||labels[hit.kind]
}

function snippet(hit:Usage,symbol:string){
  const at=hit.column-1
  if(!hit.text.startsWith(symbol,at))return hit.text.trim()
  const start=hit.text.slice(0,at).trimStart()
  return <>{start}<mark>{symbol}</mark>{hit.text.slice(at+symbol.length).trimEnd()}</>
}

type Pick=(hit:Usage)=>void
const keyOf=(hit:Usage)=>JSON.stringify([hit.path,hit.line,hit.column,hit.kind])

type ReferenceRow={path:string;hit?:Usage;count:number}
function References({groups,symbol,active,pick,current}:{
  groups:[string,Usage[]][];symbol:string;active?:Usage;pick:Pick;current?:string
}){
  const [collapsed,setCollapsed]=useState(()=>new Set<string>())
  const frame=useRef<HTMLDivElement>(null)
  const rows:ReferenceRow[]=[]
  for(const [path,hits] of groups){
    rows.push({path,count:hits.length})
    if(!collapsed.has(path))for(const hit of hits)rows.push({path,hit,count:hits.length})
  }
  const virtual=useVirtualizer({
    count:rows.length,getScrollElement:()=>frame.current,
    estimateSize:i=>rows[i].hit?28:26,overscan:6,
    getItemKey:i=>{const row=rows[i];return row.hit?keyOf(row.hit):'file:'+row.path},
  })
  const selected=active?keyOf(active):''
  const index=active?rows.findIndex(row=>row.hit===active):-1
  useLayoutEffect(()=>{
    if(index!==-1)virtual.scrollToIndex(index,{align:'auto'})
  },[selected,index,virtual])
  function toggle(path:string){
    setCollapsed(previous=>{
      const next=new Set(previous)
      if(!next.delete(path))next.add(path)
      return next
    })
  }
  return <div ref={frame} className="usage-scroll" role="region" aria-label="匹配位置" tabIndex={0}>
    <div style={{position:'relative',height:virtual.getTotalSize()}}>
      {virtual.getVirtualItems().map(row=>{
        const {path,hit,count}=rows[row.index]
        return <div key={row.key} className="usage-file" style={{position:'absolute',top:row.start,left:0,width:'100%',height:row.size}}>
          {!hit ? <Action type="button" size="xs" variant="ghost" title={path} aria-expanded={!collapsed.has(path)} onClick={()=>toggle(path)}>
            <ChevronDown aria-hidden/><span>{current===path?'当前文件':path}</span><small>{count}</small>
          </Action> : <Action type="button" size="sm" variant="ghost" className="usage-match"
            aria-label={role(hit)+' '+path+' L'+hit.line+' '+hit.text.trim()}
            title={role(hit)+' · '+hit.path+':'+hit.line+':'+hit.column+'\n'+hit.text}
            aria-current={hit===active?'location':undefined} onClick={()=>pick(hit)}>
            <small>{hit.line}</small>
            <code>{snippet(hit,symbol)}</code>
            <span className="usage-kind">{role(hit)}</span>
          </Action>}
        </div>
      })}
    </div>
  </div>
}

function Sources({rows,pick,active,symbol}:{rows:Usage[];pick:Pick;active?:Usage;symbol:string}){
  return <div className="atlas-references usage-sources">
    <AISources defaultOpen={false} label="处来源" total={rows.length} virtualRowHeight={50}
      activeId={active?keyOf(active):undefined}
      sources={rows.map(hit=>{
        const name=hit.path.split('/').pop()||hit.path
        return {id:keyOf(hit),initial:Array.from(name)[0]?.toUpperCase(),title:role(hit),
          kind:/\.mdx?$/i.test(hit.path)?'document':'code',
          content:<>
            <DocumentCitation source={{title:hit.path,location:name+':'+hit.line,excerpt:hit.text.trim()}} onOpen={()=>pick(hit)}/>
            <code>{snippet(hit,symbol)}</code>
          </>}
      })}/>
  </div>
}

export function Usages({pin, site, file, load, visit, explore, onSelect, onBack, onClose, related}: {
  onClose?:()=>void
  related?:ReactNode
  onSelect?:(site:Required<Site>)=>void; onBack?:()=>void
  file?:FileEntry; load?:Load; site?:Site; explore:(symbol:string,line:number,column:number)=>void
  pin: UsagePin; visit: (hit: Usage, symbol: string) => void
}) {
  const symbol=site?.symbol ?? ''
  const [parsed,setParsed]=useState<{file:FileEntry;rows:ReturnType<typeof bodies>}>()
  const rows=useMemo(()=>parsed?.file===file ? parsed?.rows??[] : [],[parsed,file])
  const downstream=useMemo(()=>site ? lookupCalls(rows,site) : [], [rows,site])
  const [result, setResult] = useState<Result>()
  const [error, fail] = useState('')

  const {name, commit, branch, url, workspace, repository} = pin
  useLayoutEffect(() => {
    window.dispatchEvent(new CustomEvent('triai:symbol-detail',{detail:{symbol,site:file&&site?{path:file.name,line:site.line,column:site.column}:undefined,items:result?.items ?? [],downstream}}))
  },[symbol,result,downstream,file?.name,site])
  useLayoutEffect(() => {
    return () => {window.dispatchEvent(new CustomEvent('triai:symbol-detail',{detail:{symbol:'',items:[],downstream:[]}}))}
  },[])
  useLayoutEffect(() => {
    if (!symbol) return
    setResult(undefined)
    fail('')
    const request = new AbortController()
    const local=file?fileBodies(file).catch(()=>[]):Promise.resolve([])
    void local.then(rows=>{
      if(file&&!request.signal.aborted)setParsed({file,rows})
    })
    Promise.all([lookup({name, commit, branch, url, workspace, repository}, symbol, request.signal),local]).then(([r,localRows]) => {
      if (request.signal.aborted) return
      return resolveOwners(file&&site?filterCppUsages(r,file,site):r,symbol,file,localRows,load,request.signal,setResult)
    }).catch(e => {
      if (request.signal.aborted) return
      const reason = e instanceof Error ? e.message : e
      fail(reason === 'STALE' ? '版本已变化' : reason === 'FORBIDDEN' ? '未授权访问' : '查找失败')
    })
    return () => request.abort()
  }, [name, commit, branch, url, workspace, repository, symbol, site?.line, site?.column, file, load])
  if (!symbol && !file) return <aside className="source-usages related-only" aria-label="相关知识"><Close onClose={onClose}/>{related}</aside>
  if (!symbol && file) return <Outline key={file.name} onClose={onClose} related={related} file={file} choose={target=>{
    if(onSelect)onSelect(target)
    else window.dispatchEvent(new CustomEvent('triai:atlas-visit',{detail:{path:file.name,...target}}))
  }}/>
  const items=result?.items??[]
  const byFile=new Map<string,Usage[]>()
  for(const hit of items){
    const bucket=byFile.get(hit.path)
    if(bucket)bucket.push(hit)
    else byFile.set(hit.path,[hit])
  }
  const groups=[...byFile].sort(([a],[b])=>a.localeCompare(b))
  for(const [,hits] of groups)hits.sort((a,b)=>a.line-b.line||a.column-b.column)
  // Navigation order stays stable when the selected file changes.
  const ordered=groups.flatMap(([,hits])=>hits)
  const index=ordered.findIndex(hit=>hit.path===file?.name&&site?.line===hit.line&&site.column===hit.column)
  const pick=(hit:Usage)=>visit(hit,symbol)
  const step=(delta:number)=>pick(ordered[((index<0&&delta<0?0:index)+delta+ordered.length)%ordered.length])
  const current=groups.findIndex(([path])=>path===file?.name)
  if(current>0)groups.unshift(...groups.splice(current,1))
  return (
    <aside className="source-usages usage-details" aria-label="查找用法">
      <div className="usage-heading">
        {file&&<Action type="button" size="xs" variant="ghost" className="outline-back" onClick={()=>{
          if(onBack)onBack()
          else window.dispatchEvent(new CustomEvent('triai:atlas-show-outline'))
        }}><ArrowLeft size={14}/>全部符号</Action>}
        <Close onClose={onClose}/>
      </div>
      <div className="usage-title"><Braces size={15}/><strong title={symbol}>{symbol}</strong></div>
      {!!items.length&&<div className="usage-count">
        <strong>{items.length} 处匹配</strong>
        {groups.length>1&&<span>{groups.length} 个文件</span>}
        {items.length>1&&<>
          <Action type="button" variant="ghost" size="icon-xs" title="上一处" aria-label="上一处" onClick={()=>step(-1)}><ChevronUp/></Action>
          <Action type="button" variant="ghost" size="icon-xs" title="下一处" aria-label="下一处" onClick={()=>step(1)}><ChevronDown/></Action>
        </>}
      </div>}
      <div className="usage-list">
        {!!items.length&&<References groups={groups} current={file?.name} symbol={symbol} active={ordered[index]} pick={pick}/>}
        <span role="status">{error || (!result ? '查找中…' : result.truncated ? '有文件未能检索，仅列出已查到的位置' :
          items.length ? '' : '未找到引用')}</span>
        {!!downstream.length && <section>
          <h4>函数内使用 · {downstream.length}</h4>
          {downstream.map(call => <Action type="button" size="sm" variant="ghost" key={call.line+':'+call.column} title={call.symbol}
            onClick={()=>explore(call.symbol,call.line,call.column)}><span>{call.symbol}</span><small>L{call.line}</small></Action>)}
        </section>}
        {file&&site&&<StructureRelations path={file.name} body={file.md} symbol={symbol} line={site.line} column={site.column}
          visit={(path,line)=>window.dispatchEvent(new CustomEvent('triai:atlas-visit',{detail:{path,line}}))}/>}
      </div>
      {(!!downstream.length || items.some(hit => hit.kind==='call')) && (
        <Action type="button" size="sm" variant="secondary" onClick={() => window.dispatchEvent(new CustomEvent('triai:show-calls',
          {detail:{symbol,site:file&&site?{path:file.name,line:site.line,column:site.column}:undefined,items,downstream}}))}><GitFork size={14}/>查看调用链</Action>
      )}
      {related}
      {!!items.length&&<Sources rows={ordered} active={ordered[index]} symbol={symbol} pick={pick}/>}
    </aside>
  )
}
