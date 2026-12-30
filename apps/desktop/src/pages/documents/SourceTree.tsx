import {ChevronRight, File, Folder, FolderOpen} from 'lucide-react'
import {useLayoutEffect, useMemo, useRef, useState, useSyncExternalStore, type KeyboardEvent} from 'react'

// The inline tree and file picker share folder state. Opening a directory
// should not render the source document, its highlighter or usage panels.
export function createFolders() {
  let open = new Set<string>()
  const listeners = new Set<() => void>()
  return {
    snapshot: () => open,
    subscribe(listener: () => void) {
      listeners.add(listener)
      return () => { listeners.delete(listener) }
    },
    set(next: Set<string> | ((previous: Set<string>) => Set<string>)) {
      open = typeof next === 'function' ? next(open) : next
      listeners.forEach(listener => listener())
    },
  }
}

type Entry = {name: string; path: string; folder: boolean}
type Row = Entry & {parent: number; depth: number; expanded?: boolean; position:number; siblings:number}

function directory(paths: readonly string[], search: string) {
  const root = new Map<string, Entry[]>()
  const term = search.toLowerCase()
  for (const path of paths) {
    if (term && !path.toLowerCase().includes(term)) continue
    let prefix = ''
    while(prefix.length<path.length) {
      const end = path.indexOf('/', prefix.length)
      const child = end < 0 ? path : path.slice(0, end)
      let items = root.get(prefix)
      if (!items) root.set(prefix, items = [])
      if (end < 0 || !root.has(child + '/')) {
        items.push({name:child.slice(prefix.length), path:child, folder:end >= 0})
        if(end>=0)root.set(child+'/',[])
      }
      if (end < 0) break
      prefix = child + '/'
    }
  }
  const sorted = new Set<string>()
  return (prefix:string) => {
    const entries = root.get(prefix) ?? []
    if (!sorted.has(prefix)) {
      entries.sort((a,b) => Number(b.folder) - Number(a.folder) || a.name.localeCompare(b.name))
      sorted.add(prefix)
    }
    return entries
  }
}

const rowHeight=()=>window.innerWidth<=680?38:26
function observeWidth(update:()=>void){
  window.addEventListener('resize',update)
  return ()=>window.removeEventListener('resize',update)
}
const OVERSCAN = 10
const indent = (depth:number) => 6 + 14 * Math.min(depth,6)

interface Props {
  paths: readonly string[]
  search: string
  folders: ReturnType<typeof createFolders>
  current: string
  description: string
  pick: (path:string) => void
  expand?:(folder:string)=>void
  persist?: (opened:string[]) => void
}

export function SourceTree({paths,search,folders,current,description,pick,persist,expand}:Props) {
  const HEIGHT=useSyncExternalStore(observeWidth,rowHeight,()=>26)
  const opened = useSyncExternalStore(folders.subscribe, folders.snapshot)
  useLayoutEffect(()=>{
    if(!expand)return
    if(search)expand('/')
    else for(const folder of opened)expand(folder)
  },[opened,search,expand])
  const children = useMemo(() => directory(paths,search),[paths,search])
  const {rows,widest} = useMemo(() => {
    const rows:Row[]=[]
    let width=0, widest={name:'',padding:0}
    function visit(prefix:string, parent:number, depth:number) {
      const entries=children(prefix)
      entries.forEach((item,index)=>{
        const expanded=item.folder ? !!search || opened.has(item.path) : undefined
        const at=rows.length
        rows.push({...item,expanded,parent,depth,position:index+1,siblings:entries.length})
        const estimate=indent(depth)+item.name.length*8+(item.folder?21:0)
        if (estimate>width) {width=estimate; widest={name:item.name,padding:indent(depth)+(item.folder?54:33)}}
        if (expanded) visit(item.path+'/', at, depth+1)
      })
    }
    visit('',-1,0)
    return {rows,widest}
  },[children,opened,search])

  const tree=useRef<HTMLUListElement>(null)
  const [cursor,focus]=useState('')
  const pending=useRef<number | undefined>(undefined)
  const [view,setView]=useState({first:0,size:32})
  useLayoutEffect(()=>{
    const pane=tree.current?.parentElement
    if (!pane) return
    const update=()=>{
      const first=Math.floor(pane.scrollTop/HEIGHT)
      const size=Math.ceil(pane.clientHeight/HEIGHT) || 32
      setView(old=>old.first===first && old.size===size ? old : {first,size})
    }
    const observer=typeof ResizeObserver==='undefined'?undefined:new ResizeObserver(update)
    observer?.observe(pane)
    pane.addEventListener('scroll', update, {passive:true})
    update()
    return ()=>{observer?.disconnect();pane.removeEventListener('scroll',update)}
  },[HEIGHT])
  const first=Math.max(0,Math.min(view.first,rows.length-view.size)-OVERSCAN)
  const visible=rows.slice(first,first+view.size+OVERSCAN*2)
  const tab=Math.max(0,visible.findIndex(row=>row.path===cursor))
  useLayoutEffect(()=>{
    if(pending.current===undefined)return
    const node=tree.current?.querySelector<HTMLElement>('[data-index="'+pending.current+'"]')
    if(node){pending.current=undefined;node.focus({preventScroll:true})}
  })

  function activate(row:Row) {
    if (!row.folder) return pick(row.path)
    const next=new Set(opened)
    if (!next.delete(row.path)) next.add(row.path)
    folders.set(next)
    persist?.([...next])
  }

  function move(e:KeyboardEvent<HTMLUListElement>) {
    if(e.altKey||e.ctrlKey||e.metaKey||e.shiftKey||e.nativeEvent.isComposing)return
    const at=Number((e.target as HTMLElement).dataset.index)
    const row=rows[at]
    const pane=e.currentTarget.parentElement
    if (!row || !pane) return
    let next=-1
    switch(e.key) {
      case 'ArrowRight': if(row.expanded===false)activate(row);else if(row.expanded)next=at+1;break
      case 'ArrowLeft': if(row.expanded)activate(row);else next=row.parent;break
      case 'ArrowDown': next=at+1;break
      case 'ArrowUp': next=at-1;break
      case 'Home':next=0;break
      case 'End':next=rows.length-1;break
      case 'Enter':case ' ':activate(row);break
      default:return
    }
    e.preventDefault()
    if (!rows[next]) return
    if (next*HEIGHT < pane.scrollTop) pane.scrollTop=next*HEIGHT
    else if ((next+1)*HEIGHT>pane.scrollTop+pane.clientHeight) pane.scrollTop=(next+1)*HEIGHT-pane.clientHeight
    pending.current=next
    focus(rows[next].path)
    setView({first:Math.floor(pane.scrollTop/HEIGHT),size:view.size})
  }

  return <ul className="revision-tree" ref={tree} role="tree" aria-label="发布文件" aria-describedby={description}
    onKeyDown={move} style={{paddingTop:first*HEIGHT,paddingBottom:(rows.length-first-visible.length)*HEIGHT,overflowAnchor:'none'}}>
    {visible.map((row,i)=>{
      const Icon=row.folder ? row.expanded ? FolderOpen : Folder : File
      return <li key={row.path} role="treeitem" data-row="" data-index={first+i}
        aria-label={row.name} aria-expanded={row.expanded} aria-selected={row.path===current}
        aria-level={row.depth+1} aria-posinset={row.position} aria-setsize={row.siblings}
        tabIndex={i===tab?0:-1} onFocus={()=>focus(row.path)}
        onClick={e=>{e.stopPropagation();e.currentTarget.focus({preventScroll:true});activate(row)}}>
        <div className="revision-line" style={{height:HEIGHT,paddingInlineStart:indent(row.depth)}}>
          {row.folder && <ChevronRight aria-hidden style={{transform:row.expanded?'rotate(90deg)':undefined}}/>}
          <Icon aria-hidden/><bdi title={row.name}>{row.name}</bdi>
        </div>
      </li>
    })}
    {visible.length<rows.length && <li aria-hidden style={{height:0,visibility:'hidden',whiteSpace:'pre',overflow:'hidden',paddingInlineStart:widest.padding}}>{widest.name}</li>}
  </ul>
}
