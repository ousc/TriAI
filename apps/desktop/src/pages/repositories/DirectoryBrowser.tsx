import {Button as UiButton} from '../../components/ui/Button'
import { Input } from '../../components/ui/Fields'
import {useId,useLayoutEffect,useRef,useState,useSyncExternalStore,type ReactNode} from 'react'
import {ArrowUp,Folder,FolderOpen,LocateFixed,RefreshCw,X} from 'lucide-react'
import {ServiceError} from '../../api/contracts'
import {DirectoryRow,DirectoryTree} from '@/components/kokonutui/ai-file-tree'
import type {DirectoryHost,DirectoryPage} from '../../api/directory'
import {Notice} from '../../ui/Controls'

type Props={host:DirectoryHost;release:string}
type Listing={entries:DirectoryPage['entries'];next:string|null;seen:Set<string>;loading:boolean}
type LookupRead={path:string;previous?:Listing;request:AbortController}
const pageBudget=12
const morePages='仍有目录未读取'
const encoder=new TextEncoder()
function relativePath(value:string){
  return value.length<=4096&&encoder.encode(value).length<=4096&&
    value.split('/').every(part=>part&&part!=='.'&&part!=='..'&&
      !/[\\:\p{Cc}\p{Cs}]/u.test(part)&&encoder.encode(part).length<=255)
}

export function DirectoryBrowser({host,release}:Props){
  const revoked=useSyncExternalStore(listener=>{
    host.grant.addEventListener('abort',listener)
    return ()=>host.grant.removeEventListener('abort',listener)
  },()=>host.grant.aborted)
  const [opened,setOpened]=useState<Props>()
  const [attempt,restart]=useState(0)
  const open=opened?.host===host&&opened.release===release
  const id=useId()
  // Returning to A after A → B must not revive A's old disclosure or cursor.
  if(opened&&(!open||revoked))setOpened(undefined)
  if(revoked)return null
  const Icon=open?FolderOpen:Folder
  return <div className="directory-browser">
    <UiButton type="button" aria-expanded={open} aria-controls={open?id:undefined}
      onClick={()=>setOpened(open?undefined:{host,release})}>
      <Icon aria-hidden="true"/>{open?'收起文件':'浏览文件'}
    </UiButton>
    {!open&&<span className="directory-version">当前发布 · <bdi>{release}</bdi></span>}
    {open&&<div id={id}><Contents key={JSON.stringify([host.workspace,host.repository,release,attempt])} host={host} release={release}
      retry={()=>{if(!host.grant.aborted)restart(n=>n+1)}}/></div>}
  </div>
}

function Contents({host,release,retry}:Props & {retry:()=>void}){
  const description=useId()
  const [folders,setFolders]=useState(new Map<string,Listing>())
  const [failed,setFailed]=useState<'unbound'|'unavailable'>()
  const [selected,select]=useState('')
  const pending=useRef(new Map<string,AbortController>())
  const pinned=useRef<string|undefined>(undefined)
  const [commit,setCommit]=useState<string>()
  const [draft,setDraft]=useState('')
  const [target,setTarget]=useState('')
  const [message,setMessage]=useState('')
  const lookupRead=useRef<LookupRead|undefined>(undefined)
  const remaining=useRef(0)
  const form=useRef<HTMLFormElement>(null)
  const composing=useRef(false)
  const tree=useRef<HTMLDivElement>(null)
  const focusSelection=useRef(false)

  function cancel(path:string){
    for(const [name,request] of pending.current){
      if(!path||name===path||name.startsWith(path+'/')){
        pending.current.delete(name)
        request.abort()
      }
    }
  }

  async function read(path:string,previous?:Listing,locating=false){
    if(host.grant.aborted||pending.current.has(path))return
    const request=new AbortController()
    const active=()=>!request.signal.aborted&&!host.grant.aborted&&pending.current.get(path)===request
    if(locating)lookupRead.current={path,previous,request}
    pending.current.set(path,request)
    const existing=previous??{entries:[],next:null,seen:new Set<string>(),loading:false}
    setFolders(map=>new Map(map).set(path,{...existing,loading:true}))
    try{
      const page=await host.list(release,path,existing.next,request.signal)
      if(!active())return
      // Individual pages are validated at the bridge. Check the invariants
      // spanning requests here, including the commit pinned by the root.
      const names=new Set(existing.entries.map(entry=>entry.name))
      if(page.release!==release||page.repository!==host.repository||page.workspace!==host.workspace||
        page.path!==path||(pinned.current!==undefined&&pinned.current!==page.commit)||
        (page.next!==null&&existing.seen.has(page.next))||page.entries.some(entry=>names.has(entry.name)))
        throw new Error()
      pinned.current=page.commit
      setCommit(page.commit)
      const seen=new Set(existing.seen)
      if(page.next)seen.add(page.next)
      setFolders(map=>new Map(map).set(path,{
        entries:[...existing.entries,...page.entries],next:page.next,seen,loading:false,
      }))
    }catch(error){
      if(!active())return
      cancel('')
      setFolders(new Map())
      setFailed(error instanceof ServiceError&&error.code==='NO_RELEASE'?'unbound':'unavailable')
    }finally{
      if(pending.current.get(path)===request)pending.current.delete(path)
      if(lookupRead.current?.request===request)lookupRead.current=undefined
    }
  }
  useLayoutEffect(()=>{
    void read('')
    return ()=>{
      cancel('')
      lookupRead.current=undefined
      focusSelection.current=false
      pinned.current=undefined
    }
  },[host,release])

  function stopLookup(){
    setTarget('')
    setMessage('')
    const active=lookupRead.current
    if(!active)return
    lookupRead.current=undefined
    if(pending.current.get(active.path)!==active.request)return
    // A submitted page consumes its cursor. Stop following the path but let
    // this one page settle, unless collapse or a scope change cancels it.
    if(active.previous?.next)return
    pending.current.delete(active.path)
    active.request.abort()
    // Roll back only the loading indicator this lookup created. Other open
    // directories and their independent reads belong to the tree.
    setFolders(map=>{
      const next=new Map(map)
      if(active.previous)next.set(active.path,active.previous)
      else next.delete(active.path)
      return next
    })
  }
  function locate(path:string){
    if(host.grant.aborted||!commit)return
    if(!relativePath(path)){
      setMessage('仓库相对路径无效')
      return
    }
    setMessage('')
    remaining.current=pageBudget
    // A pointer click does not focus buttons on all WebKit platforms.
    // Keep the form as origin until the user moves away or the row is ready.
    if(!form.current?.contains(document.activeElement))
      form.current?.querySelector('input')?.focus({preventScroll:true})
    setTarget(path)
  }
  useLayoutEffect(()=>{
    if(!target||failed||host.grant.aborted||!commit)return
    let path=''
    const names=target.split('/')
    // The input is never sent to the host. Every path component must first
    // occur in its parent's pinned listing, with exactly the same spelling.
    for(let i=0;i<=names.length;i++){
      const listing=folders.get(path)
      if(listing?.loading||pending.current.has(path))return
      const entry=listing?.entries.find(item=>item.name===names[i])
      if(!listing||(!entry&&listing.next&&i<names.length)){
        if(!remaining.current){
          setTarget('')
          setMessage(morePages)
          return
        }
        remaining.current--
        void read(path,listing,true)
        return
      }
      if(i===names.length)break
      if(!entry||(!entry.directory&&i<names.length-1)){
        setTarget('')
        setMessage('当前发布未找到此路径')
        return
      }
      path=path?path+'/'+entry.name:entry.name
      if(!entry.directory)break
    }
    focusSelection.current=!!form.current?.contains(document.activeElement)
    select(path)
    setDraft(path)
    setTarget('')
  },[target,folders,failed,host,commit,release])
  useLayoutEffect(()=>{
    if(!focusSelection.current||target||host.grant.aborted)return
    focusSelection.current=false
    const row=tree.current?.querySelector<HTMLElement>('[data-row][aria-selected="true"]')
    if(!row||!form.current?.contains(document.activeElement))return
    row.focus({preventScroll:true})
    row.firstElementChild?.scrollIntoView?.({block:'nearest',inline:'nearest'})
  },[selected,target,host])

  function rows(path:string,depth:number):ReactNode{
    const folder=folders.get(path)
    if(!folder)return null
    return <>
      {folder.entries.map(entry=>{
        const name=path?path+'/'+entry.name:entry.name
        const expanded=entry.directory?folders.has(name):undefined
        return <DirectoryRow key={name} name={entry.name} depth={depth} expanded={expanded}
          selected={selected===name} activate={()=>{
            if(host.grant.aborted)return
            stopLookup()
            select(name)
            setDraft(name)
            if(!entry.directory)return
            if(!expanded){void read(name);return}
            cancel(name)
            setFolders(map=>new Map([...map].filter(([p])=>p!==name&&!p.startsWith(name+'/'))))
          }}>
          {expanded&&rows(name,depth+1)}
        </DirectoryRow>
      })}
      {folder.loading&&<li role="none"><Notice>正在读取目录…</Notice></li>}
      {!folder.loading&&!folder.entries.length&&!folder.next&&<li role="none"><Notice>目录为空</Notice></li>}
      {folder.next&&<li role="none"><UiButton type="button" disabled={folder.loading}
        onClick={event=>{
          event.stopPropagation()
          stopLookup()
          const last=event.currentTarget.parentElement?.previousElementSibling
          if(last instanceof HTMLElement&&last.hasAttribute('data-row'))last.focus()
          void read(path,folder)
        }}>加载更多</UiButton></li>}
    </>
  }
  if(failed)return <>
    <div className="directory-scope"><span>发布 · {release}</span></div>
    {failed==='unbound'?<Notice>当前连接未绑定此发布的目录。</Notice>:<>
      <Notice tone="error">目录不可用</Notice>
      <UiButton type="button" onClick={retry}><RefreshCw aria-hidden size={16}/>重新读取目录</UiButton>
    </>}
  </>
  return <>
    <div id={description} className="directory-scope">
      <span>发布 · {release}</span>
      {commit&&<code>提交 · {commit}</code>}
    </div>
    {commit&&<form className="directory-locate" ref={form} aria-label="发布内定位"
      onSubmit={event=>{
        event.preventDefault()
        if(composing.current)return
        if(target)stopLookup()
        else locate(draft)
      }}
      onKeyDown={event=>{
        if(event.nativeEvent.isComposing||event.nativeEvent.keyCode===229)return
        if(event.key==='Escape'&&target){event.preventDefault();stopLookup()}
      }}>
      <label>仓库相对路径
        <Input className="field" value={draft} autoComplete="off" autoCapitalize="none" spellCheck={false}
          onCompositionStart={()=>{composing.current=true}}
          onCompositionEnd={()=>{composing.current=false}}
          onChange={event=>{stopLookup();setDraft(event.target.value)}}/>
      </label>
      <UiButton type="submit" disabled={!draft}>
        {target?<X aria-hidden/>:<LocateFixed aria-hidden/>}
        {target?'取消定位':message===morePages?'继续定位':'定位'}
      </UiButton>
      {selected.includes('/')&&!target&&<UiButton type="button" onClick={event=>{
        event.currentTarget.form?.querySelector('input')?.focus({preventScroll:true})
        const parent=selected.slice(0,selected.lastIndexOf('/'))
        setDraft(parent)
        locate(parent)
      }}><ArrowUp aria-hidden/>上级目录</UiButton>}
    </form>}
    {message&&<Notice>{message}</Notice>}
    <div ref={tree}><DirectoryTree description={description}>{rows('',0)}</DirectoryTree></div>
    {selected&&<output><bdi>{selected}</bdi></output>}
  </>
}
