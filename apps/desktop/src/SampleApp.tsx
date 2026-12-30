import {Button as UiButton} from './components/ui/Button'
import { Checkbox, Input } from './components/ui/Fields'
import {Modal} from './components/ui/Modal'
import { Field } from './ui/Controls'
import { App, useRevoked } from './App'
import { createFixture } from './api/fixture'
import { navigate, useRoute } from './navigation/routes'
import { sampleHost } from './pages/overview/sampleHost'
import { useReadingPreferences } from './pages/settings/SettingsPage'
import { composing, shortcuts, useDialogFocus, useShortcuts } from './navigation/keyboard'
import { useRef, useState } from 'react'
import { ServiceError, type Release } from './api/contracts'
import { Activity, ArrowRight, Braces, Check, ChevronDown, ChevronRight, ChevronsUpDown, CodeXml, Droplet, FolderGit2, GitBranch, GitCompare, Hexagon, ListTree, Plus, Search, Settings2, X } from 'lucide-react'
import { forVersion, matrix, versions, visibleRows, type Row, type Version } from './sample'

const views = [
  { name: '调用层级', icon: ListTree },
  { name: '版本差异', icon: GitCompare },
  { name: '事件时间轴', icon: Activity },
]

function Setup({ current, onChange, cancel }: {
  current: Version | null, onChange: (value: Version | null) => void, cancel: () => void,
}) {
  const [branch, setBranch] = useState<string>(current?.branch ?? 'main')
  const [binding, setBinding] = useState<string>(current?.dependency ?? versions[0].dependency)
  const [error, setError] = useState(false)
  const target = versions.find(v => v.branch === branch)!
  return <form className="setup" onSubmit={e => {
    e.preventDefault()
    if (target.dependency !== binding) return setError(true)
    onChange(target)
  }}>
    <div className="sample-flex"><h2>{current ? '工作区设置' : '添加样本仓库'}</h2>
      <UiButton type="button" aria-label="关闭设置" onClick={cancel}><X /></UiButton></div>
    <p>仅使用内置样本，不读取本地文件。</p>
    <Field label="仓库"><Field.Option>messenger</Field.Option></Field>
    <Field label="分支" value={branch} onValueChange={nextValue=> { setBranch(nextValue); setError(false) }}>
      {versions.map(v => <Field.Option value={v.branch} key={v.commit}>{v.branch} · {v.commit}</Field.Option>)}
    </Field>
    <Field label="依赖绑定" error={error ? `此分支仅收录了 ${target.dependency} 的样本，请调整绑定后重试。` : undefined} value={binding} onValueChange={nextValue=> setBinding(nextValue)}>
      {versions.map(v => <Field.Option value={v.dependency} key={v.bus}>{v.dependency} · {v.bus}</Field.Option>)}
    </Field>
    <div className="sample-flex">
      <UiButton className="primary">{error ? '重试' : '打开工作区'}<ArrowRight /></UiButton>
      {current && <UiButton type="button" onClick={() => onChange(null)}>移除样本</UiButton>}
    </div>
  </form>
}

function Honey({ row, version, timeline }: { row: Row, version: Version, timeline: boolean }) {
  const bus = row.file.startsWith('bus/')
  const [expanded, setExpanded] = useState(false)
  return <aside className="honey" aria-label="蜜原文">
    <div className="section"><Droplet />蜜 <span className="label">{timeline || row.kind === 'IPC' ? '运行记录' : '代码片段'}</span></div>
    <h2><Braces />{row.name}</h2>
    <p>{row.note}</p>
    <div className="source"><strong>{bus ? 'event-bus' : 'messenger'}</strong><code>{bus ? version.bus : version.commit}</code></div>
    <UiButton className="location" aria-expanded={expanded} onClick={() => setExpanded(!expanded)}>
      <CodeXml />{row.file}:{row.line}<ChevronsUpDown />
    </UiButton>
    <pre>{row.excerpt.map((line, i) => expanded || i === 1 ?
      <span key={i} className={i === 1 ? 'highlight' : ''}><i>{row.line + i - 1}</i>{line}</span> : null)}</pre>
    <UiButton className="context" onClick={() => setExpanded(!expanded)}>{expanded ? '收起上下文' : '展开上下文'}</UiButton>
    <div className="record"><Activity />运行蜜 · EVENT
      <dl>
        <dt>消息标识</dt><dd>msg-{version.commit.slice(0,4)}</dd>
        <dt>事件</dt><dd>{row.event}</dd>
        <dt>起点</dt><dd>+{row.time.toFixed(1)} ms</dd>
        <dt>持续时间</dt><dd>{row.duration.toFixed(1)} ms</dd>
      </dl>
    </div>
  </aside>
}

function Reader({ version, view, input, initial }: { version: Version, view: number, input: React.RefObject<HTMLInputElement | null>, initial?:Row }) {
  const data = forVersion(version)
  const [query, setQuery] = useState('')
  const [collapsed, setCollapsed] = useState(new Set<string>())
  const [changesOnly, setChangesOnly] = useState(false)
  const [selection, select] = useState({ row: initial ?? data.find(r => r.kind === 'IPC')!, version })
  const shown = visibleRows(data, collapsed, query)
  function toggle(name: string) {
    const next = new Set(collapsed)
    if (next.has(name)) next.delete(name)
    else next.add(name)
    setCollapsed(next)
  }
  const chosen = view === 0 && !shown.includes(selection.row) ? shown[0] : selection.row
  const comparison = matrix.filter(([,old,now]) => !changesOnly || old !== now)
  return <div className="reader">
    <div className="panel" onKeyDown={e => {
      if (composing(e.nativeEvent) || (e.key !== shortcuts.forward && e.key !== shortcuts.backward)) return
      const buttons = [...e.currentTarget.querySelectorAll<HTMLButtonElement>('button.item')]
      const index = buttons.indexOf(e.target as HTMLButtonElement)
      if (index < 0) return
      e.preventDefault()
      const next = buttons[index + (e.key === shortcuts.forward ? 1 : -1)]
      next?.focus()
      next?.click()
    }}>
      {view === 0 && <>
        <div className="tools">
          <div className="search"><Search /><Input ref={input} placeholder="搜索函数、文件或调用类型" aria-label="搜索调用" value={query} onChange={e => setQuery(e.target.value)} onKeyDown={e => { if (!composing(e.nativeEvent) && e.key === shortcuts.cancel) setQuery('') }} />
            {query ? <UiButton aria-label="清除搜索" onClick={() => setQuery('')}><X /></UiButton> : <kbd>{shortcuts.search}</kbd>}
          </div>
          <UiButton disabled={!!query.trim()} onClick={() => setCollapsed(collapsed.size ? new Set() : new Set(data.map(r => r.name)))}>{collapsed.size ? '全部展开' : '全部折叠'}</UiButton>
        </div>
        <div className="columns"><span>符号 · {shown.length}</span><span>调用类型</span></div>
        {shown.map(row => {
          const hasChildren = !query.trim() && data[data.indexOf(row)+1]?.depth > row.depth
          const closed = collapsed.has(row.name)
          return <div key={row.name} className={'call ' + (chosen === row ? 'active' : '')}
            style={{paddingLeft: 12 + (query.trim() ? 0 : row.depth * 18)}}>
            {hasChildren ? <UiButton aria-label={(closed ? '展开 ' : '折叠 ') + row.name} aria-expanded={!closed} onClick={() => toggle(row.name)}>
              {closed ? <ChevronRight/> : <ChevronDown/>}
            </UiButton> : <span className="stub"/>}
            <UiButton className="item" aria-pressed={chosen === row} onClick={() => select({ row, version })}
              onKeyDown={e => {
                if (!composing(e.nativeEvent) && hasChildren &&
                  (e.key === shortcuts.expand && closed || e.key === shortcuts.collapse && !closed)) {
                  e.preventDefault()
                  toggle(row.name)
                }
              }}>
              <Braces/><span><strong>{row.name}</strong><small>{row.file}:{row.line}</small></span>
              <span className={row.kind === 'IPC' ? 'kind ipc' : 'kind'}>{row.kind}</span>
            </UiButton>
          </div>
        })}
        {!shown.length && <p className="empty">没有匹配的调用。<UiButton onClick={() => setQuery('')}>清除筛选</UiButton></p>}
      </>}
      {view === 1 && <>
        <div className="tools">调用目标 · release → main
          <label><Checkbox checked={changesOnly} onCheckedChange={checked => {
            setChangesOnly(checked)
            if (checked && !matrix.some(([name,a,b]) => name === chosen.name && a !== b)) {
              select({ row: data.find(r => r.name === 'send')!, version })
            }
          }} />仅看变更</label>
        </div>
        <table><thead><tr><th>符号</th>{[versions[1], versions[0]].map(v => <th key={v.branch}>{v.branch}<small>{v.commit}</small></th>)}</tr></thead>
          <tbody>{comparison.map(([name, old, now]) => <tr key={name}><th>{name}</th>
            {[versions[1], versions[0]].map((v,i) => {
              const value = i === 0 ? old : now
              const row = forVersion(v).find(r => r.name === name)
              return <td key={v.branch} className={old === now ? '' : old ? 'changed' : 'added'}>
                {row ? <UiButton className="item" aria-label={v.branch + ' ' + name} aria-pressed={chosen === row && v === selection.version}
                  onClick={() => select({ row, version: v })}>{value}</UiButton> : '—'}
              </td>
            })}
          </tr>)}</tbody>
        </table>
        <p className="legend"><i/>修改 <i/>新增　— 未收录</p>
      </>}
      {view === 2 && <>
        <div className="tools">EVENT · msg-{version.commit.slice(0,4)} <span>相对时间 / ms</span></div>
        <div className="axis">{[0,3,6,9,12].map(n => <span key={n}>{n}</span>)}</div>
        {data.map(row => <UiButton key={row.name} className="item event" aria-pressed={chosen === row} onClick={() => select({row, version})}>
          <span>{row.event}<small>{row.name}</small></span>
          <span className="track"><i style={{left: row.time/12*100 + '%', width: row.duration/12*100 + '%'}} /></span>
          <code>{row.duration.toFixed(1)}</code>
        </UiButton>)}
      </>}
    </div>
    {chosen && <Honey key={selection.version.commit + chosen.name} row={chosen} version={selection.version} timeline={view === 2} />}
  </div>
}

export function SampleApp() {
  const route = useRoute()
  const [service] = useState(() => createFixture())
  const [scenario] = useState(()=>new URLSearchParams(location.search).get('scenario') ?? '')
  const [workspace] = useState(()=>sampleHost(scenario))
  const [resolve] = useState(()=>{
    let offline=scenario==='offline'
    return async (scope:Release|undefined,signal:AbortSignal)=>{
      if (!workspace.ready()) throw new ServiceError('NO_RELEASE')
      const context=await service.call('context',scope ?? {},signal)
      if (signal.aborted) throw new ServiceError('CANCELLED')
      if (offline) {offline=false;throw new ServiceError('UNAVAILABLE')}
      return context
    }
  })
  const [version, setVersion] = useState<Version | null>(versions[0])
  if (useRevoked(workspace.grant)) return <App service={service} workspaceHost={workspace}/>
  if (location.hash && (route?.page !== 'calls' || route.context)) return <>
    <div className="workspace-line">
      <UiButton onClick={() => navigate({page:'calls'})}>返回调用样本</UiButton>
      <span className="label">{scenario==='sync'?'内置样本 · 同步操作仅在内存中演示，不会访问远端或发布':'内置样本 · 模拟目录选择'}</span>
    </div>
    <App resolve={resolve} workspaceHost={workspace} />
  </>
  return <SampleReader version={version} setVersion={setVersion}/>
}

function SampleReader({version, setVersion,initial}: {version:Version | null; setVersion:(v:Version | null) => void;initial?:Row}) {
  useReadingPreferences()
  const [setup, setSetup] = useState(false)
  const [view, setView] = useState(0)
  const input = useRef<HTMLInputElement>(null)
  const focus = useDialogFocus(setup)
  const openSetup = (event: React.MouseEvent<HTMLButtonElement>) => {
    focus.remember(event)
    setSetup(true)
  }
  useShortcuts({
    count: views.length,
    openView: version ? setView : undefined,
    search: view === 0 && version ? () => input.current?.focus() : undefined,
    dismiss: setup ? () => setSetup(false) : undefined,
  })
  return <div className="shell">
    <nav aria-label="工作区导航">
      <div className="brand"><Hexagon/><Droplet/>TriAI</div>
      <UiButton className="workspace" ref={focus.fallback} aria-haspopup="dialog" onClick={openSetup}>
        <FolderGit2/>{version ? 'messenger' : '添加样本'}<ChevronsUpDown/>
      </UiButton>
      <small>知识库</small>
      <UiButton onClick={() => navigate({page:'overview',context:version ? {workspace:'fixture',release:version.commit} : undefined})}>
        <FolderGit2/>工作区概览
      </UiButton>
      {views.map(({ icon: Icon, name }, i) =>
        <UiButton key={name} disabled={!version} onClick={() => { setView(i); setSetup(false) }}
          aria-current={!setup && version && i === view ? 'page' : undefined}>
          <Icon/>{name}<kbd>{shortcuts.view(i)}</kbd>
        </UiButton>)}
      <UiButton className="settings" aria-haspopup="dialog" onClick={openSetup}><Settings2/>工作区设置</UiButton>
    </nav>
    <main>
      <header><FolderGit2/>工作区 {version && <><ChevronRight/>messenger</>}<span className="label"><Hexagon/>内置样本</span></header>
      {setup && <Modal title="工作区设置" close={()=>setSetup(false)}>
        <Setup current={version} onChange={value => { setVersion(value); setSetup(false); setView(0) }} cancel={() => setSetup(false)} />
      </Modal>}
      {version ? <section>
          <div className="title"><h1>{views[view].name}</h1>
            <UiButton aria-haspopup="dialog" onClick={openSetup}><GitBranch/>{version.branch}<code>{version.commit}</code><ChevronDown/></UiButton>
          </div>
          <div className="meta"><Check/>样本已载入 <span>·</span> 依赖 {version.dependency} <code>{version.bus}</code></div>
          <Reader input={input} key={view + version.commit} view={view} version={version} initial={view === 0 ? initial : undefined}/>
        </section> : <div className="empty">
          <FolderGit2/><h2>工作区为空</h2><p>选择内置仓库、分支及依赖，浏览样本快照。</p>
          <UiButton className="primary" aria-haspopup="dialog" onClick={openSetup}><Plus/>添加样本仓库</UiButton>
        </div>}
    </main>
  </div>
}
