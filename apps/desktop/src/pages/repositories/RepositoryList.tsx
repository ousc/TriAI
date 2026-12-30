import {Button as UiButton} from '../../components/ui/Button'
import { useEffect, useRef, useState } from 'react'
import { FolderGit2, Plus, RefreshCw, LayoutGrid, Table2 } from 'lucide-react'
import { ServiceError } from '../../api/contracts'
import { Notice } from '../../ui/Controls'
import EmptyState from '@/components/kokonutui/empty-state'
import './revision-tree.css'
import '../overview/workspace.css'
import {SyncPanel} from './SyncPanel'
import type {SyncHost} from './sync'

export type Repository = { id: string; name: string; path: string }
export type Catalog = { revision: string; repositories: readonly Repository[] }

// Scoped to one granted workspace. The host owns path validation and exchanges
// an opaque, short-lived directory handle for a repository identity.
export interface RepositoryHost {
  synchronization?:SyncHost & {workspace:string}
  list(signal: AbortSignal): Promise<Catalog>
  pickDirectory(signal: AbortSignal): Promise<string | null>
  bind(input: {revision: string; handle: string}, signal: AbortSignal): Promise<{
    catalog: Catalog; id: string; status: 'added' | 'duplicate'
  }>
  // This operation only edits the workspace's bindings. No filesystem deletion.
  unbind(input: {revision: string; id: string}, signal: AbortSignal): Promise<Catalog>
}

export type RepositoryView='cards'|'table'
export function RepositoryModes({view,setView}:{view:RepositoryView;setView:(mode:RepositoryView)=>void}){
  return <div className="repository-modes" role="group" aria-label="仓库视图">
    <UiButton type="button" aria-label="卡片视图" title="卡片视图" aria-pressed={view==='cards'} onClick={()=>setView('cards')}><LayoutGrid aria-hidden/></UiButton>
    <UiButton type="button" aria-label="表格视图" title="表格视图" aria-pressed={view==='table'} onClick={()=>setView('table')}><Table2 aria-hidden/></UiButton>
  </div>
}

export function RepositoryList({host, selection,workspace}: {host: RepositoryHost; selection?: string; workspace?:string}) {
  const [view,setView]=useState<RepositoryView>('cards')
  const [catalog, setCatalog] = useState<Catalog | null>(null)
  const [highlight, setHighlight] = useState(selection)
  const [confirm, setConfirm] = useState<string | null>(null)
  const [expanded,setExpanded]=useState<string>()
  const [note, setNote] = useState<{text:string; error?:boolean} | null>(null)
  const [busy, setBusy] = useState(false)
  const pending = useRef<AbortController | null>(null)
  const rows = useRef(new Map<string, HTMLLIElement>())
  const addButton = useRef<HTMLButtonElement>(null)
  const empty=useRef<HTMLDivElement>(null)
  const restoreAdd = useRef(false)

  async function run(action: (signal: AbortSignal) => Promise<void>) {
    if (pending.current) return
    const controller = new AbortController()
    pending.current = controller
    setBusy(true)
    setNote(null)
    try {
      await action(controller.signal)
    } catch (error) {
      if (controller.signal.aborted) return
      const code = error instanceof ServiceError ? error.code : null
      if (code === 'CANCELLED') return
      const text = code === 'FORBIDDEN' || code === 'UNAUTHORIZED' ? '未获授权'
        : code === 'STALE_PARENT' ? '仓库配置已变化' : '仓库操作失败'
      setNote({error:true,text})
    } finally {
      if (controller === pending.current) {
        pending.current = null
        setBusy(false)
      }
    }
  }

  function reload() {
    setConfirm(null)
    return run(async signal => {
      const snapshot = await host.list(signal)
      if (!signal.aborted) setCatalog(snapshot)
    })
  }

  useEffect(() => {
    setCatalog(null)
    void reload()
    return () => {
      pending.current?.abort()
      pending.current = null
    }
  }, [host])
  useEffect(() => setHighlight(selection), [selection])
  useEffect(() => {
    if (busy) return
    if (restoreAdd.current) {
      restoreAdd.current = false
      const target=(addButton.current??empty.current?.querySelector('button'))
      target?.focus()
    } else if (highlight && catalog) rows.current.get(highlight)?.focus()
  }, [highlight, catalog, note, busy])

  function add() {
    if (!catalog) return
    void run(async signal => {
      const handle = await host.pickDirectory(signal)
      if (handle === null || signal.aborted) return
      const result = await host.bind({revision:catalog.revision, handle}, signal)
      if (signal.aborted) return
      setCatalog(result.catalog)
      setHighlight(result.id)
      setNote({text:result.status === 'duplicate' ? '仓库已绑定' : '已添加仓库'})
    })
  }
  function remove(id: string) {
    if (!catalog || confirm !== id) return
    void run(async signal => {
      const updated = await host.unbind({revision:catalog.revision, id}, signal)
      if (signal.aborted) return
      restoreAdd.current = true
      setConfirm(null)
      setHighlight(undefined)
      setCatalog(updated)
      setNote({text:'已解除绑定'})
    })
  }
  const repositories = catalog?.repositories
  return <div className="workspace-content" aria-busy={busy}>
    {!!repositories?.length&&<div className="workspace-line">
      <RepositoryModes view={view} setView={setView}/>
      <UiButton ref={addButton} className="primary" disabled={!catalog || busy || confirm !== null} onClick={add}>
        <Plus/>添加仓库
      </UiButton>
    </div>}
    {note && <Notice tone={note.error ? 'error' : 'info'}>{note.text}</Notice>}
    {note?.error && <UiButton disabled={busy} onClick={reload}><RefreshCw/>刷新列表</UiButton>}
    {!catalog && busy && <Notice>正在读取仓库…</Notice>}
    {repositories && !repositories.length && <div ref={empty}>
      <EmptyState title="尚未绑定仓库。" description="添加本地仓库" onAdd={busy?undefined:add}/>
    </div>}
    {repositories && highlight && !repositories.some(repo => repo.id === highlight) &&
      <Notice>当前仓库不在授权列表中</Notice>}
    <ul className="repository-list catalog-list" data-view={view} aria-label="授权仓库">
      {view==='table'&&!!repositories?.length&&<li aria-hidden="true" className="catalog-head"><span>仓库</span><span>本地路径</span><span>操作</span></li>}
      {repositories?.map(repo => <li key={repo.id} tabIndex={-1} className="repository-row"
        ref={node => { if (node) rows.current.set(repo.id,node); else rows.current.delete(repo.id) }}
        data-selected={highlight === repo.id} data-detail={expanded===repo.id||confirm===repo.id}>
        <div className="workspace-line">
          <h2><FolderGit2/>{repo.name}</h2><code>{repo.path}</code><div className="catalog-actions">
          <UiButton aria-label={'分支与同步 '+repo.name} aria-expanded={expanded===repo.id} disabled={busy||confirm!==null}
            onClick={()=>{setHighlight(repo.id);setExpanded(expanded===repo.id?undefined:repo.id)}}>分支与同步</UiButton>
          <UiButton aria-label={'解除绑定 ' + repo.name} disabled={busy || confirm !== null}
            onClick={() => setConfirm(repo.id)}>解除绑定</UiButton></div>
        </div>
        {expanded===repo.id && (host.synchronization && host.synchronization.workspace===workspace ?
          <fieldset className="sync-scope" disabled={busy||confirm!==null}>
            <SyncPanel key={JSON.stringify([host.synchronization.workspace,repo.id,catalog?.revision])}
              scope={{workspace:host.synchronization.workspace,repository:repo.id}} host={host.synchronization}/>
          </fieldset> :
          <Notice>分支与同步不可用</Notice>)}
        {confirm === repo.id && <div role="group" aria-label="确认解除绑定" className="workspace-line confirm">
          <strong>从工作区移除 {repo.name}，保留源文件和历史快照。</strong>
          <UiButton autoFocus disabled={busy} onClick={() => { setConfirm(null); rows.current.get(repo.id)?.focus() }}>取消</UiButton>
          <UiButton disabled={busy} onClick={() => remove(repo.id)}>确认解除绑定</UiButton>
        </div>}
      </li>)}
    </ul>
  </div>
}
