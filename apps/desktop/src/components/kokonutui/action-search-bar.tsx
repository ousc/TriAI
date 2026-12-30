import {GitPullRequest} from 'lucide-react'
import CommandButton from './command-button'
import {Input as ControlInput} from '@/components/ui/Fields'
import {Button as ControlButton} from '@/components/ui/Button'
"use client";

/**
 * @author: @kokonutui
 * @description: Command Palette with ⌘K and fuzzy matching, adapted for triAI
 * @version: 2.0.0
 * @date: 2026-10-14
 * @license: MIT
 * @website: https://kokonutui.com
 * @github: https://github.com/kokonut-labs/kokonutui
 */

// Adapted for triAI. Commands are closed, read-only routes. No history of queries is retained.
import {
  Activity, ArrowRight, BookOpen, Braces, Check, FileSearch, FolderGit2, GitCompare,
  History, LayoutDashboard, Link2, ListChecks, ListTree, Search, Settings, X,
} from 'lucide-react'
import {useEffect, useId, useLayoutEffect, useRef, useState, useSyncExternalStore, type KeyboardEvent} from 'react'
import type {Management} from '../../api/repositoryManagement'
import {ServiceError, type Service, type ErrorCode} from '../../api/contracts'
import {composing} from '../../navigation/keyboard'
import {navigate, pages, type Context, type Route} from '../../navigation/routes'
import {Feedback} from '../../ui/feedback/Feedback'
import {flushSync} from 'react-dom'
import {Modal} from '../ui/Modal'
import Loader from './loader'

type Page = Route['page']
const icons = {
  overview:LayoutDashboard,pulls:GitPullRequest, repositories:FolderGit2, knowledge:BookOpen, search:Search,
  calls:ListTree, impact:Activity, compare:GitCompare, honey:FileSearch, review:Check,
  integrations:Link2, tasks:ListChecks, settings:Settings,
}
type Props = {
  available: readonly Page[]
  current: Route
  pageLink?:(page:Page)=>Route
  workspace: string
  context?: Context
  service?: Service
  grant?: AbortSignal
  repository?: string
}
type CommandItem = {id:string; label:string; detail?:string; icon:typeof Search; route:Route}
type Results = {text:string; items:CommandItem[]; error?:ErrorCode}
const WORD_BREAK = /[\s\-_/.]/;
const WHITESPACE = /\s+/g;
const APPLE_PLATFORM = /mac|iphone|ipad/i;

const isWordStart = (text: string, i: number) =>
  i === 0 || WORD_BREAK.test(text[i - 1] ?? "");

/** The first word start at or after `from` that holds `ch`, else `from`. */
function nextWordStart(t: string, ch: string, from: number) {
  for (let j = from; j < t.length; j++) {
    if (t[j] === ch && isWordStart(t, j)) {
      return j;
    }
  }
  return from;
}

function subsequence(t: string, q: string, preferWordStarts: boolean) {
  const matches: number[] = [];
  let score = 0;
  let from = 0;
  for (const ch of q) {
    let i = t.indexOf(ch, from);
    if (i < 0) {
      return null;
    }
    const prev = matches.at(-1);
    // Unless it continues a run, jump ahead to a word start holding `ch`.
    if (preferWordStarts && (prev === undefined || i !== prev + 1)) {
      i = nextWordStart(t, ch, i);
    }
    score += prev !== undefined && i === prev + 1 ? 6 : 1;
    score += isWordStart(t, i) ? 8 : 0;
    score -= prev === undefined ? i * 0.5 : (i - prev - 1) * 0.2;
    matches.push(i);
    from = i + 1;
  }
  return { score, matches };
}

/**
 * Fuzzy match. Returns the matched character indices and a score that favours
 * contiguous runs, word starts and early matches; null when `query` is not a
 * subsequence of `text`.
 */
export function fuzzyMatch(
  text: string,
  query: string
): { score: number; matches: number[] } | null {
  const t = text.toLowerCase();
  const q = query.toLowerCase().replace(WHITESPACE, "");
  if (!q) {
    return { score: 0, matches: [] };
  }
  const at = t.indexOf(q);
  if (at >= 0) {
    const matches = Array.from({ length: q.length }, (_, k) => at + k);
    return { score: 100 - at + (isWordStart(t, at) ? 30 : 0), matches };
  }
  return subsequence(t, q, true) ?? subsequence(t, q, false);
}


async function lookup(service:Service, context:Context, text:string, signal:AbortSignal) {
  const {workspace,release}=context
  const fetchPage=(mode:'exact'|'text')=>service.call('search',{workspace,release,text,mode,limit:8},signal)
  let page
  try {
    page=await fetchPage('text')
  } catch (e) {
    if (signal.aborted || !(e instanceof ServiceError) || e.code!=='INDEX_NOT_READY') throw e
    page=await fetchPage('exact')
  }
  if (page.workspace!==workspace || page.release!==release) throw new ServiceError('BAD_FRAME')
  const commands=new Map<string,CommandItem>()
  for (const hit of page.items) {
    if (!/^(0|[1-9][0-9]*)$/.test(hit.entity) || !hit.label.trim()) throw new ServiceError('BAD_FRAME')
    commands.set(hit.entity,{
      id:'symbol-'+hit.entity, label:hit.label, detail:'调用 · '+hit.entity, icon:Braces,
      route:{page:'calls',context:{workspace,release},selection:hit.entity},
    })
  }
  return [...commands.values()]
}

function Palette({available,current,workspace,context,service,repository,grant,close,pageLink}:Props & {close:(navigating?:boolean)=>void}) {
  const uid=useId()
  const input=useRef<HTMLInputElement>(null)

  const [query,setQuery]=useState('')
  const [index,select]=useState(0)
  const [results,setResults]=useState<Results>()
  const [attempt,retry]=useState(0)
  const [ime,compose]=useState(false)
  const text=query.trim()
  const remote=Boolean(text && service && context && available.includes('calls') && available.includes('search') && !ime)
  const visible=remote && results?.text===text ? results : undefined

  useEffect(()=>{
    if (!remote || !context || !service || grant?.aborted) return
    const request=new AbortController()
    const cancel=()=>request.abort()
    grant?.addEventListener('abort',cancel,{once:true})
    const timer=window.setTimeout(async()=>{
      if (request.signal.aborted) return
      try {
        const items=await lookup(service,context,text,request.signal)
        if (!request.signal.aborted) setResults({text,items})
      } catch(e) {
        if (!request.signal.aborted) setResults({text,items:[],error:e instanceof ServiceError?e.code:'UNAVAILABLE'})
      }
    },220)
    return ()=>{
      window.clearTimeout(timer)
      grant?.removeEventListener('abort',cancel)
      cancel()
    }
  },[remote,text,service,context,grant,attempt])

  const pagesInScope=context?available:available.filter(page=>
    page==='pulls'||page==='overview'||page==='repositories'||(service&&(page==='tasks'||page==='settings'||page==='integrations')))
  const commands:CommandItem[]=pagesInScope.map(page=>({
    id:page, label:pages[page], icon:icons[page], route:{page,context},
    detail:page==='repositories'?repository:page==='overview'?workspace:undefined,
  }))
  if (context && available.includes('overview')) commands.push({
    id:'latest',label:'打开最新发布',icon:History,route:{page:'overview'},
  })
  const rows=commands.flatMap(item=>{
    const match=fuzzyMatch(item.label,text) ?? fuzzyMatch(item.detail??'',text) ?? fuzzyMatch(item.id,text)
    return match?[{item,score:match.score}]:[]
  }).sort((a,b)=>b.score-a.score).map(row=>row.item).concat(visible?.items??[])
  const active=Math.min(index,rows.length-1)
  const activeId=active>=0?uid+'-'+active:undefined
  useLayoutEffect(()=>{
    if (activeId) document.getElementById(activeId)?.scrollIntoView?.({block:'nearest'})
  },[activeId])
  function choose(item:CommandItem) {
    if (grant?.aborted) return
    // Navigation remounts the release reader (and therefore this trigger).
    // Put focus on the persistent navigation control for the destination.
    flushSync(()=>close(true))
    navigate(pageLink&&item.id===item.route.page?pageLink(item.route.page):item.route)
    const target=document.querySelector<HTMLButtonElement>('[data-workspace-page="'+item.route.page+'"]')
    const fallback=['knowledge','calls','impact','honey'].includes(item.route.page)?'search':'overview'
    const focus=target??document.querySelector<HTMLButtonElement>('[data-workspace-page="'+fallback+'"]')
    focus?.focus()
  }
  function keydown(e:KeyboardEvent<HTMLInputElement>) {
    if (composing(e.nativeEvent) || ime || e.metaKey || e.ctrlKey || e.altKey || e.shiftKey || !rows.length) return
    switch(e.key) {
      case 'ArrowDown': select((active+1)%rows.length);break
      case 'ArrowUp': select((active+rows.length-1)%rows.length);break
      case 'Home': select(0);break
      case 'End': select(rows.length-1);break
      case 'Enter': choose(rows[active]);break
      default: return
    }
    e.preventDefault()
  }

  return <Modal title="命令面板" close={()=>close()} composingText={ime} initialFocus={input}
    dismissOutside className="rounded-xl shadow-2xl">
    <div className="rounded-xl border border-solid border-[var(--line)] bg-[var(--panel)] p-2">
      <div className="flex px-2 py-1 text-primary">
        <Search aria-hidden="true"/>
        <ControlInput aria-label="查找命令与符号" role="combobox" ref={input} type="text"
          aria-autocomplete="list" aria-controls={uid} aria-expanded="true" aria-activedescendant={activeId}
          className="min-w-0 flex-1 rounded-md px-2 py-2 text-foreground" autoComplete="off" spellCheck={false}
          value={query} onKeyDown={keydown} onCompositionStart={()=>compose(true)} onCompositionEnd={()=>compose(false)}
          onChange={e=>{
            if (e.target.value.trim()!==text) setResults(undefined)
            setQuery(e.target.value)
            select(0)
          }}/>
        <ControlButton type="button" aria-label="关闭命令面板" onClick={()=>close()}><X aria-hidden="true"/></ControlButton>
      </div>
      <div id={uid} role="listbox" aria-label="命令与符号" aria-busy={remote&&!visible}
        className="max-h-[55vh] overflow-y-auto overscroll-contain">
        {rows.map(({id,label,detail,icon:Icon},i)=>
          <div role="option" key={id} id={uid+'-'+i} aria-selected={active===i}
            className="flex cursor-pointer rounded-md px-3 py-2 text-foreground aria-selected:bg-[var(--hover)] aria-selected:text-primary"
            onMouseDown={e=>e.preventDefault()} onClick={()=>choose(rows[i])}
            onPointerMove={e=>{if(e.pointerType==='mouse')select(i)}}>
            <Icon aria-hidden="true"/>
            <span className="min-w-0 flex-1 truncate">{label}</span>
            {detail&&<span className="max-w-1/2 truncate text-xs text-muted-foreground">{detail}</span>}
            {id===current.page?<Check aria-label="当前页面"/>:<ArrowRight aria-hidden="true"/>}
          </div>)}
      </div>
      {remote&&!visible?<Loader title="正在检索…" size="sm"/>:visible?.error?
        <Feedback code={visible.error} retry={()=>{setResults(undefined);retry(n=>n+1);input.current?.focus()}}/>:
        !rows.length&&<Feedback code="EMPTY"/>}
    </div>
  </Modal>
}

export default function ActionSearchBar({management,...props}:Omit<Props,'repository'> & {management?:Management}) {
  const revoked=useSyncExternalStore(listener=>{
    management?.grant.addEventListener('abort',listener)
    return ()=>management?.grant.removeEventListener('abort',listener)
  },()=>Boolean(management?.grant.aborted))
  const repository=!revoked && management?.workspace===props.workspace && management.repositories.length===1?
    management.repositories[0]:undefined
  return <CommandTrigger key={JSON.stringify([props.workspace,props.context?.release,revoked])}
    {...props} repository={repository}/>
}

function CommandTrigger(props:Props) {
  const [open,setOpen]=useState(false)
  const button=useRef<HTMLButtonElement>(null)
  const previous=useRef<HTMLElement|null>(null)
  function close(navigating=false) {
    if(navigating) previous.current=null
    setOpen(false)
  }
  useLayoutEffect(()=>{
    if (open) return
    const node=previous.current
    previous.current=null
    if (node?.isConnected) node.focus()
  },[open])
  useLayoutEffect(()=>{
    function toggle(e:globalThis.KeyboardEvent) {
      if (e.defaultPrevented || e.repeat || composing(e) || !(e.metaKey||e.ctrlKey) ||
        e.altKey || e.shiftKey || e.key.toLowerCase()!=='k') return
      if (!open && document.querySelector('[aria-modal="true"]')) return
      e.preventDefault()
      e.stopPropagation()
      if (open) close()
      else {
        const node=document.activeElement
        previous.current=node instanceof HTMLElement && node!==document.body?node:button.current
        setOpen(true)
      }
    }
    window.addEventListener('keydown',toggle,true)
    return ()=>window.removeEventListener('keydown',toggle,true)
  },[open])
  return <>
    <CommandButton ref={button} type="button" global={false} aria-haspopup="dialog" aria-expanded={open}
      aria-label="命令面板" aria-keyshortcuts="Meta+k Control+k"
      onClick={()=>{previous.current=button.current;setOpen(true)}}>快速查找</CommandButton>
    {open&&<Palette {...props} close={close}/>}
  </>
}
