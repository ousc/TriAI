import {ClientDownload} from './ClientDownload'
import {TriMark} from '../brand/TriMark'
import { useLayoutEffect, useRef, useState, type ReactNode, type Ref } from 'react'
import * as Collapsible from '@radix-ui/react-collapsible'
import {
  Activity, Bell, CalendarClock, ChevronDown, ChevronLeft, ChevronRight, FolderGit2, GitPullRequest,
  LayoutGrid, MessageCircle, PanelLeft, PlugZap, Plus, Search, Settings2,
} from 'lucide-react'
import { motion } from 'motion/react'
import { Button } from '@/preview/ui/button'
import {
  Breadcrumb, BreadcrumbItem, BreadcrumbLink, BreadcrumbList, BreadcrumbPage,
  BreadcrumbSeparator,
} from '@/preview/ui/breadcrumb'
import CommandButton from '../../components/kokonutui/command-button'
import { ClaudeMark, CodexMark } from '../clients/marks'
import { useWorkspaceRail, WorkspaceRail } from './WorkspaceRail'
import { WindowControls } from './WindowControls'
import './preview-shell.css'
import './title-bar.css'

export interface PreviewShellProps {
  browser?: boolean
  current: string
  onNavigate: (page: string) => void
  onAdd?: () => void
  onSearch?: () => void
  commandRef?: Ref<HTMLDivElement>
  counts?: readonly number[]
  unread?: number
  available?: readonly string[]
  title?: string
  children?: ReactNode
}

const labels: Record<string,string> = {
  chat:'对话', overview:'概览', stats:'使用统计', repositories:'仓库', synced:'已同步',
  updating:'更新中', issues:'需处理', schedule:'同步计划', pulls:'提交请求', search:'查找',
  integrations:'Agent 接入', codex:'Codex', claude:'Claude Code', settings:'设置', notifications:'通知',
}
const parents: Record<string,string> = {
  synced:'repositories', updating:'repositories', issues:'repositories', codex:'integrations', claude:'integrations',
}

function Group({ name, children }: { name:string; children:ReactNode }) {
  return <Collapsible.Root defaultOpen>
    <Collapsible.Trigger className="preview-category">{name}<ChevronDown aria-hidden/></Collapsible.Trigger>
    <Collapsible.Content forceMount>{children}</Collapsible.Content>
  </Collapsible.Root>
}

export function PreviewShell({browser,current,onNavigate,onAdd,onSearch,commandRef,counts,unread,available,title,children}: PreviewShellProps) {
  const toolbar = useRef<HTMLElement>(null)
  // Startup views and filters share a URL, so browser history alone cannot
  // distinguish them. Never leave the current workspace with these buttons.
  const [trail,record] = useState({pages:[current],at:0})
  useLayoutEffect(()=>{
    record(old=>{
      if(old.pages[old.at]===current)return old
      const pages=[...old.pages.slice(0,old.at+1),current].slice(-64)
      return {pages,at:pages.length-1}
    })
  },[current])
  function visit(at:number){
    if(!trail.pages[at])return
    record({...trail,at})
    onNavigate(trail.pages[at])
  }
  const [atlasName,setAtlasName] = useState('')
  useLayoutEffect(()=>{
    function update(event:Event){
      const name=(event as CustomEvent<unknown>).detail
      setAtlasName(typeof name==='string'?name:'')
    }
    window.addEventListener('triai:atlas-name',update)
    return ()=>window.removeEventListener('triai:atlas-name',update)
  },[])
  const [subpage,setSubpage] = useState('')
  const [hasCommands, setHasCommands] = useState(false)
  useLayoutEffect(()=>{
    const slot = toolbar.current?.querySelector('.command-slot')
    if (!slot || !onSearch || !commandRef) {
      setHasCommands(false)
      return
    }
    const syncCommands = ()=>setHasCommands(!!slot.firstElementChild)
    syncCommands()
    const observer = new MutationObserver(syncCommands)
    observer.observe(slot,{childList:true})
    return ()=>observer.disconnect()
  },[commandRef,onSearch])
  const visible = (id:string) => !available || available.includes(id)
  const parent = parents[current]
  const category = parent ?? current
  // Read the tab selected by keyboard, pointer or a deep link. The tab group
  // lives inside the reader and can mount after the toolbar is already visible.
  useLayoutEffect(()=>{
    const label = category==='settings'?'设置分类':category==='integrations'?'选择 Agent':''
    const container = toolbar.current?.parentElement
    setSubpage('')
    if (!label || !container) return
    function syncTab() {
      const tab=container?.querySelector<HTMLElement>(
        ':scope > section [role="tablist"][aria-label="'+label+'"] [role="tab"][aria-selected="true"]'
      )
      setSubpage(tab?.textContent?.trim() || '')
    }
    syncTab()
    const observer=new MutationObserver(syncTab)
    observer.observe(container,{subtree:true,childList:true,attributeFilter:['aria-selected']})
    return ()=>observer.disconnect()
  },[category])
  const repositoryName = category==='repositories' ? atlasName : ''
  const rail = useWorkspaceRail(repositoryName)
  const {compact} = rail
  function navigate(id:string) {
    if(repositoryName && (id==='repositories'||parents[id]==='repositories')){
      window.dispatchEvent(new Event('triai:atlas-close'))
    }
    onNavigate(id)
  }
  const child = repositoryName || subpage || (title!==labels[category] ? title : undefined) ||
    (category==='integrations' && parent ? labels[current] : undefined)
  function item(id:string, icon?:ReactNode, count?:number) {
    if (!visible(id)) return null
    const active = category==='integrations' ? id==='integrations' : current===id
    return <Button key={id} type="button" title={labels[id]} aria-label={labels[id]}
      variant={active?'secondary':'ghost'} data-workspace-page={id} aria-current={active?'page':undefined}
      onClick={()=>navigate(id)}>
      {icon}<span>{labels[id]}</span>{count!=null&&<em>{count}</em>}
    </Button>
  }
  return <>
    <header className="preview-toolbar" ref={toolbar} data-reader={repositoryName?true:undefined}>
      {!browser&&<WindowControls/>}
      <div className="rail-titlebar">
      <Button className="preview-fold" size="icon" variant="ghost" type="button" aria-label="侧栏" title="侧栏"
        aria-controls="preview-side" aria-expanded={!compact} onClick={rail.toggle}>
        <PanelLeft aria-hidden/>
      </Button>
      {!browser&&<>
      <Button variant="ghost" size="icon" type="button" title="后退" aria-label="后退"
        disabled={trail.at===0} onClick={()=>visit(trail.at-1)}><ChevronLeft aria-hidden/></Button>
      <Button variant="ghost" size="icon" type="button" title="前进" aria-label="前进"
        disabled={trail.at+1===trail.pages.length} onClick={()=>visit(trail.at+1)}><ChevronRight aria-hidden/></Button>
      </>}
      </div>
      <Breadcrumb className="preview-path" aria-label="当前位置"><BreadcrumbList>
        {browser&&<><BreadcrumbItem><BreadcrumbLink href="#overview" onClick={event=>{event.preventDefault();onNavigate('overview')}}>工作区</BreadcrumbLink></BreadcrumbItem><BreadcrumbSeparator/></>}
        {child && labels[category] && <><BreadcrumbItem>
          {category==='repositories' ? <BreadcrumbLink href="#repositories" onClick={e=>{
              e.preventDefault()
              navigate(category)
            }}>仓库</BreadcrumbLink> :
            <span>{labels[category]}</span>}
        </BreadcrumbItem><BreadcrumbSeparator/></>}
        <BreadcrumbItem><motion.span key={child||category} initial={child&&!document.documentElement.hasAttribute('data-reduce-motion')?{opacity:0}:false} animate={{opacity:1}}>
          <BreadcrumbPage>{child || labels[category] || current}</BreadcrumbPage>
        </motion.span></BreadcrumbItem>
      </BreadcrumbList></Breadcrumb>
      {children}
      <div className="command-slot" ref={commandRef}/>
      {onSearch && !hasCommands && <div className="command-slot preview-quick">
        <CommandButton type="button" aria-haspopup="dialog" onClick={onSearch}>快速查找</CommandButton>
      </div>}
      {onAdd && <Button type="button" className="top-add" onClick={onAdd} aria-label="添加仓库"><Plus aria-hidden/><span>添加仓库</span></Button>}
    </header>
    <aside id="preview-side" className="workspace-side preview-side" hidden={!!repositoryName && compact} data-compact={compact}>
      <div className="tri-mark" aria-label="TriAI">
        <Button variant="ghost" type="button" title="工作区概览" aria-label="工作区概览" onClick={()=>onNavigate('overview')}>
          <TriMark/><b>TriAI</b>
        </Button>
        {!browser&&onAdd&&<Button variant="ghost" size="icon" type="button" title="添加仓库" aria-label="添加仓库" onClick={onAdd}><Plus aria-hidden/></Button>}
        {!browser&&onSearch&&<Button variant="ghost" size="icon" type="button" title="快速查找" aria-label="快速查找" onClick={onSearch}><Search aria-hidden/></Button>}
      </div>
      <div role="navigation" aria-label="工作区功能" className="preview-navigation" onKeyDown={event=>{
        if (event.altKey||event.ctrlKey||event.metaKey||event.nativeEvent.isComposing) return
        const buttons = Array.from(event.currentTarget.querySelectorAll<HTMLElement>('button,a[href]')).filter(b=>b.getClientRects().length)
        const index = buttons.indexOf(event.target as HTMLButtonElement)
        const next = event.key==='ArrowDown'||event.key==='ArrowRight'?index+1:event.key==='ArrowUp'||event.key==='ArrowLeft'?index-1:
          event.key==='Home'?0:event.key==='End'?buttons.length-1:null
        if(index>=0 && next!==null){event.preventDefault();buttons[(next+buttons.length)%buttons.length]?.focus()}
      }}>
        <Group name="工作区">
          {item('chat',<MessageCircle aria-hidden/>)}
          {item('overview',<LayoutGrid aria-hidden/>)}
          {item('stats',<Activity aria-hidden/>)}
          {item('repositories',<FolderGit2 aria-hidden/>,counts?.[3])}
          <div className="preview-twigs">{['synced','updating','issues'].map((id,i)=>item(id,null,counts?.[i]))}</div>
          {item('pulls',<GitPullRequest aria-hidden/>)}
          {item('schedule',<CalendarClock aria-hidden/>)}
          {available?.includes('search') && item('search',<Search aria-hidden/>)}
        </Group>
        {visible('integrations') && <Group name="连接">
          {item('integrations',<PlugZap aria-hidden/>)}
          <div className="preview-twigs">
            {item('codex',<CodexMark size={18}/>)}
            {item('claude',<ClaudeMark size={18}/>)}
          </div>
        </Group>}
        <div className="preview-bottom">
          {browser&&(import.meta.env.DEV||import.meta.env.MODE==='web')&&<ClientDownload/>}
          {item('notifications',<Bell aria-hidden/>,unread||undefined)}
          {item('settings',<Settings2 aria-hidden/>)}
        </div>
      </div>
      <WorkspaceRail rail={rail} browser={!!browser}/>
    </aside>
  </>
}
