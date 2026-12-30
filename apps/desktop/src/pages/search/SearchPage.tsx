import {Button as UiButton} from '../../components/ui/Button'
import { Select } from '@/components/ui/Select'
import { Input } from '../../components/ui/Fields'
import { useEffect, useId, useRef, useState } from 'react'
import { ArrowUpRight, Search, X } from 'lucide-react'
import AISources from '../../components/kokonutui/ai-sources'
import { ServiceError, type Release } from '../../api/contracts'
import { Notice } from '../../ui/Controls'
import { useReadingFilter, useReturnFocus } from '../reading'
import { ChannelStatus, fingerprint, labels, pinnedChannels, type Channels } from './ChannelStatus'
import './search.css'

const groups = {code:'代码', document:'文档', runtime:'运行记录'}
type Origin = keyof typeof groups
type Mode = 'exact'|'hybrid'
export type SearchRequest = Release & {
  text:string; repository?:string; origin?:Origin; mode:Mode; cursor?:string
}
export type SearchLocation = Release & {
  repository:string; origin:Origin; entity:string; fragment:string
}
export type SearchHit = SearchLocation & {
  label:string; excerpt:string; reason:string; score:number
} & ({channel:'exact'} | {channel:'text'|'vector'; generation:string})
export type SearchResult = Release & {
  channels:Channels; items:SearchHit[]; next_cursor:string|null
  coverage:'complete'|'partial'|'unknown'
}
// The host applies repository/source filters BEFORE pagination, pins a single
// ranked window and resolves opaque fragments against that same release.
export type SearchHost = {
  repositories:readonly string[]
  search:(request:SearchRequest,signal:AbortSignal)=>Promise<SearchResult>
} & ({inline:true} | {inline?:false; locate:(location:SearchLocation)=>void | {title:string; text:string}})
type Props = {context:Release; host:SearchHost}

function locationOf(hit:SearchHit):SearchLocation {
  const {workspace,release,repository,origin,entity,fragment} = hit
  return {workspace,release,repository,origin,entity,fragment}
}

type Window = SearchResult & { mode:Mode; seen:Set<string>; excluded:boolean }

// The authorized excerpt is already in this page. Keep its original byte
// range and line breaks, without requesting the entire file or log.
function Fragment({hit,text}:{hit:SearchHit;text:string}){
  const id=useId()
  const trigger=useRef<HTMLButtonElement>(null)
  const [open,setOpen]=useState(false)
  const at=hit.excerpt.indexOf(text)
  if(at<0&&hit.channel==='exact')return <Notice>片段与检索内容不符</Notice>
  const left=Array.from(at<0?'':hit.excerpt.slice(0,at))
  const right=Array.from(at<0?hit.excerpt:hit.excerpt.slice(at+text.length))
  const highlight=at<0?null:<mark>{text}</mark>
  const close=()=>{setOpen(false);trigger.current?.focus()}
  return <>
    <div className="lookup-line">
      <small>{hit.repository} · {labels[hit.channel]} · {hit.reason} · 相关度 {hit.score.toLocaleString('zh-CN',{maximumSignificantDigits:4})}</small>
      <UiButton type="button" ref={trigger} aria-expanded={open} aria-controls={open?id:undefined}
        aria-label={(open?'收起片段 ':'定位片段 ')+hit.label} onClick={()=>setOpen(value=>!value)}>
        {open?'收起片段':'定位片段'}<ArrowUpRight aria-hidden/>
      </UiButton>
    </div>
    {!open&&<pre>{left.length>40?'…':''}{left.slice(-40).join('')}{highlight}
      {right.slice(0,64).join('')}{right.length>64?'…':''}</pre>}
    {open&&<div className="lookup-fragment" role="region" aria-label={hit.label+' · '+hit.reason}
      id={id} tabIndex={-1} ref={node=>{if(node&&document.activeElement===trigger.current)node.focus()}}
      onKeyDown={event=>{if(event.key==='Escape'){event.stopPropagation();close()}}}>
      <small>{hit.repository} · {hit.reason} · {hit.release}</small>
      <pre>{left.join('')}{highlight}{right.join('')}</pre>
      <UiButton onClick={close}><X aria-hidden/>收起</UiButton>
    </div>}
  </>
}

function merge(host:SearchHost, req:SearchRequest, result:SearchResult, previous?:Window):Window {
  const sameRelease = (x:Release) => x.workspace === req.workspace && x.release === req.release
  if (!sameRelease(result)) throw new ServiceError('BAD_FRAME')
  const channels = pinnedChannels(req,result.channels)
  const seen = new Set(previous?.seen)
  if (previous && fingerprint(previous.channels) !== fingerprint(channels)) throw new ServiceError('BAD_CURSOR')
  if (result.next_cursor !== null) {
    if (!result.next_cursor || seen.has(result.next_cursor)) throw new ServiceError('BAD_CURSOR')
    seen.add(result.next_cursor)
  }
  const key = (item:SearchHit) => JSON.stringify(locationOf(item))
  const items = new Map<string,SearchHit>(previous?.items.map(item => [key(item),item] as const))
  let excluded = previous?.excluded ?? false
  for (const hit of result.items) {
    if (!sameRelease(hit) || !host.repositories.includes(hit.repository) ||
        (req.repository && req.repository !== hit.repository) || !Object.hasOwn(groups,hit.origin) ||
        (req.origin && req.origin !== hit.origin) || !hit.entity || !hit.fragment || !Number.isFinite(hit.score) ||
        (hit.channel !== 'exact' && (req.mode === 'exact' || !hit.generation ||
          channels[hit.channel]?.generation !== hit.generation))) {
      excluded = true
      continue
    }
    if (!items.has(key(hit))) items.set(key(hit),hit)
  }
  const coverage = [result.coverage, previous?.coverage]
  return {...result,channels,items:[...items.values()],seen,excluded,mode:req.mode,
    coverage:coverage.includes('unknown') ? 'unknown' : coverage.includes('partial') ? 'partial' : 'complete'}
}

function Results({host,request,restart,reset}:{
  host:SearchHost; request:SearchRequest; restart:()=>void; reset?:()=>void
}) {
  const [page,setPage] = useState<Window>()
  const restore = useReturnFocus('search')
  const [preview,setPreview] = useState<{title:string; text:string; key:string}>()
  const errors = {
    timeout:'检索超时',
    expired:'发布或索引版本不一致',error:'无法读取检索结果',
    invalid:'检索条件无效',missing:'指定发布不可用',
    denied:'无权查看结果',
  }
  const [state,setState] = useState<'busy'|'ready'|'cancelled'|keyof typeof errors>('busy')
  const active = useRef<AbortController|null>(null)
  const busy = state === 'busy'
  function cancel() {
    active.current?.abort()
    setState('cancelled')
  }
  async function load(controller:AbortController, prev?:Window) {
    const {signal} = controller
    if (signal.aborted) return
    setState('busy')
    let req:SearchRequest = prev?.next_cursor ? {...request,mode:prev.mode,cursor:prev.next_cursor} : request
    try {
      let result:SearchResult
      try {
        result = await host.search(req,signal)
      } catch (error) {
        if (signal.aborted || prev || req.mode !== 'hybrid' ||
          !(error instanceof ServiceError && error.code === 'INDEX_NOT_READY')) throw error
        req = {...request,mode:'exact'}
        result = await host.search(req,signal)
      }
      if (signal.aborted) return
      if (request.mode==='hybrid' && req.mode==='exact') {
        result = {...result,channels:{text:null,vector:null},
          coverage:result.coverage==='unknown'?'unknown':'partial'}
      }
      setPage(merge(host,req,result,prev))
      setState('ready')
    } catch (error) {
      if (signal.aborted) return
      const code = error instanceof ServiceError && error.code
      if (code === 'FORBIDDEN' || code === 'UNAUTHORIZED' || code === 'NO_RELEASE') setPage(undefined)
      setState(code==='BAD_CURSOR'||code==='BAD_FRAME'?'expired':
        code==='NO_RELEASE'?'missing':code==='BAD_QUERY'?'invalid':code==='TIMEOUT'?'timeout':
        code==='UNAUTHORIZED'||code==='FORBIDDEN'?'denied':code==='CANCELLED'?'cancelled':'error')
    }
  }
  useEffect(() => {
    const controller = new AbortController()
    setPage(undefined)
    setPreview(undefined)
    setState('busy')
    active.current = controller
    const timer = setTimeout(() => void load(controller),150)
    return () => {
      clearTimeout(timer)
      active.current?.abort()
    }
    // The parent keys each result window by the entire request and attempt.
  },[host])
  return <div aria-label="搜索结果" role="region">
    {page && <ChannelStatus channels={page.channels} onlyExact={request.mode==='exact'} busy={busy} retry={restart}/>}
    {busy && <div className="lookup-line"><span role="status">检索中…</span>
      <UiButton onClick={cancel}><X aria-hidden="true"/>取消</UiButton></div>}
    {state === 'cancelled' && <div className="lookup-line">已取消检索<UiButton onClick={restart}>重新搜索</UiButton></div>}
    {state!=='busy' && state!=='ready' && state!=='cancelled' && <div className="lookup-line">
      <Notice tone="error">{errors[state]}</Notice>
      {state!=='denied' && <UiButton onClick={restart}>重新搜索</UiButton>}
    </div>}
    {page && <>
      {page.excluded && <Notice>已排除不匹配项</Notice>}
      {(page.items.length>0 || page.coverage!=='complete') && <p role="status">候选 · {page.items.length}
        {page.coverage==='unknown'?' · 覆盖范围未知':page.coverage==='partial'?' · 部分覆盖':''}</p>}
      {!page.items.length && state==='ready' && !page.next_cursor && <div className="lookup-line">
        {page.coverage==='complete' && !page.excluded && <span role="status">无匹配结果</span>}
        {host.inline && page.coverage==='partial' && !page.excluded && <span>已检索片段中无命中</span>}
        {host.inline && page.coverage==='unknown' && <span>当前范围没有可检索片段</span>}
        {reset && <UiButton onClick={reset}>清除筛选</UiButton>}
      </div>}
      {Object.entries(groups).map(([origin,label]) => {
        const hits = page.items.filter(hit=>hit.origin===origin)
        if(host.inline)return hits.length>0&&<div className="lookup-group lookup-native" key={origin}>
          <AISources label={label} sources={hits.map(hit=>({
            id:hit.fragment,kind:hit.origin,title:hit.label,
            content:<Fragment hit={hit} text={request.text}/>,
          }))}/>
        </div>
        return hits.length > 0 && <div className="lookup-group" key={origin}>
          <h2>{label} <small>{hits.length}</small></h2>
          <ul>{hits.map(hit => <li key={JSON.stringify(locationOf(hit))}>
            <div className="lookup-line">
              <strong>{hit.label}</strong><span>{hit.repository}</span>
              <UiButton {...restore(JSON.stringify(locationOf(hit)))} onClick={()=>{
                const location = locationOf(hit)
                const detail = host.locate(location)
                setPreview(detail ? {...detail,key:JSON.stringify(location)} : undefined)
              }} aria-label={'定位片段 '+hit.label}>
                定位片段<ArrowUpRight aria-hidden="true"/>
              </UiButton>
            </div>
            <pre>{hit.excerpt}</pre>
            {preview && preview.key===JSON.stringify(locationOf(hit)) && <div role="region" aria-label={preview.title}>
              <div className="lookup-line">
                <strong>{preview.title}</strong>
                <UiButton aria-label="收起片段" onClick={()=>setPreview(undefined)}>收起</UiButton>
              </div>
              <pre>{preview.text}</pre>
            </div>}
            <small>{labels[hit.channel]} · {hit.reason} · 相关度 {hit.score.toLocaleString('zh-CN',{maximumSignificantDigits:4})}</small>
          </li>)}</ul>
        </div>
      })}
      {page.next_cursor && state==='ready' &&
        <UiButton onClick={()=>{
          active.current?.abort()
          const controller = new AbortController()
          active.current = controller
          void load(controller,page)
        }}>加载更多</UiButton>}
    </>}
  </div>
}

function SearchForm({context,host}:Props) {
  const [text,setText] = useReadingFilter('search.text','')
  const [composing,setComposing] = useState(false)
  const [repository,setRepository] = useReadingFilter('search.repository','')
  const [origin,setOrigin] = useReadingFilter<Origin|''>('search.origin','')
  const [selected,setMode] = useReadingFilter<Mode>('search.mode','hybrid')
  const mode=selected
  const [attempt,setAttempt] = useState(0)
  const restart = () => setAttempt(n=>n+1)
  const reset = () => { setOrigin(''); setRepository(''); setMode('hybrid') }
  const unavailable=!!repository&&!host.repositories.includes(repository)
  const request:SearchRequest = {workspace:context.workspace,release:context.release,
    text:text.trim(),mode,repository:repository||undefined,origin:origin||undefined}
  return <div className="lookup">
    <p>发布 <code>{context.release}</code></p>
    <form role="search" aria-label="跨来源检索" className={host.inline?'lookup-inline':undefined}
      onSubmit={event=>{event.preventDefault(); if (!composing) restart()}}>
      <label>检索内容<Input className="field" type="search" value={text}
        onCompositionStart={()=>setComposing(true)} onCompositionEnd={()=>setComposing(false)}
        onChange={e=>setText(e.target.value)}/></label>
      <label>仓库<Select aria-label="仓库" value={repository} onValueChange={nextValue=>setRepository(nextValue)}>
        <Select.Option value="">所有仓库</Select.Option>
        {unavailable&&<Select.Option value={repository} disabled>仓库不可用</Select.Option>}
        {host.repositories.map(id=><Select.Option key={id} value={id}>{id}</Select.Option>)}
      </Select></label>
      <label>来源<Select aria-label="来源" value={origin} onValueChange={nextValue=>setOrigin(nextValue as Origin|'')}>
        <Select.Option value="">全部来源</Select.Option>
        {Object.entries(groups).map(([id,label])=><Select.Option key={id} value={id}>{label}</Select.Option>)}
      </Select></label>
      <label>方式<Select aria-label="方式" value={mode} onValueChange={nextValue=>setMode(nextValue as Mode)}>
        <Select.Option value="hybrid">混合</Select.Option><Select.Option value="exact">精确</Select.Option>
      </Select></label>
      <UiButton className="primary" disabled={!request.text || composing || unavailable}><Search aria-hidden="true"/>搜索</UiButton>
    </form>
    {unavailable&&<Notice>请选择可访问的仓库</Notice>}
    {request.text && !composing && !unavailable && <Results key={JSON.stringify([request,attempt])} request={request}
      host={host} restart={restart} reset={repository || origin || mode!=='hybrid'?reset:undefined}/>}
  </div>
}

export function SearchPage(props:Props) {
  return <SearchForm key={JSON.stringify([props.context.workspace,props.context.release,props.host.repositories])} {...props}/>
}
