import {Loading} from '../../components/ui/Loading'
import {InlineCitations,useInlineSources} from './InlineCitations'
import type {OpenSource} from './inlineSources'
import type {ManualLink} from './linkStore'
import {useCode} from './Code'
import { useDeferredValue, useLayoutEffect, useMemo, useRef, useState, type ReactNode } from 'react'
import { Ask } from '../assistant/Ask'
import * as Popover from '@radix-ui/react-popover'
import { ChevronLeft, ExternalLink, FileText, Copy, Languages } from 'lucide-react'
import { Button } from '../../components/ui/Button'
import { SourceSearch } from './SourceSearch'
import AIInlineEdit, {sourceIdentifier} from '../../components/kokonutui/ai-inline-edit'
import { hasEnglish, parse, type FileEntry, type Fragment } from './library'
import { Body, resolve } from './Body'
import { RelatedKnowledge } from './RelatedKnowledge'
import { ManualLinks } from './ManualLinks'
import { isMarkdown, type Load, type Span } from './linkStore'
import { SourceImage } from './SourceImage'
import {remember,treePosition,type Reading} from './sourceSession'
import type {Site} from './usageBody'
import { Usages, type Usage, type UsagePin } from './Usages'
import './manual.css'
import {useSourcePanels} from './SourcePanels'

type Props = {
  site?: Site
  onSelectOutline?: (site: Required<Site>) => void
  onShowOutline?: () => void
  find?: (symbol: string, line?:number, column?:number) => void
  usagePin?: UsagePin
  onAtlasOpen?: OpenSource
  visitUsage?: (hit: Usage, symbol: string) => void
  inline?: boolean
  resume?: Reading
  scope: string
  blobs: FileEntry[]
  current: string
  paths: string[]
  load: Load
  open: (path: string, focus?: Span) => void
  tree: (search: string, picked: () => void, displayedPath: string) => ReactNode
  message: string
  image?: string
  openExternal?: (path: string) => Promise<void>
  code?: FileEntry
  focus?: Span & {navigation?:boolean}
}
export default function Documents({
  site,
  onSelectOutline,
  onShowOutline,
  find,
  usagePin,
  onAtlasOpen,
  visitUsage,
  inline,
  resume,
  scope,
  blobs,
  current,
  paths,
  tree,
  message,
  image,
  openExternal,
  code,
  focus,
  load,
  open,
}: Props) {
  const panels=useSourcePanels(site,current)
  const [menu, setMenu] = useState(false)
  const [search, filter] = useState('')
  const cite = useRef<((range: { start: number; end: number; from: number; to: number }) => void) | null>(
    null,
  )
  const [trail, go] = useState<string[]>([])
  const [raw, show] = useState(false)
  const view = useRef<HTMLDivElement>(null)
  const restored = useRef<Reading | undefined>(undefined)
  const treeView = useRef<HTMLDivElement>(null)
  useLayoutEffect(() => {
    const container = treeView.current
    if (!inline || !container || !paths.length || search || menu) return
    const position = treePosition(scope)
    container.scrollLeft = position.left
    container.scrollTop = position.top
  }, [inline, scope, paths, !!current, search, menu])
  const [language,setLanguage]=useState<'zh'|'en'>('zh')
  const languageScroll=useRef<{key:string;heading:number;fraction:number}|undefined>(undefined)
  const [linked, setLinked] = useState<FileEntry[]>([])
  const [linkMessage, setLinkMessage] = useState('')
  const requestId = useRef(0)
  const all = useMemo(() => {
    const entries = new Map([...linked, ...blobs].map(b => [b.name, b]))
    return [...entries.values()].filter(b => isMarkdown(b.name)).map(b => parse(b, language))
  }, [blobs, linked, language])
  const active = all.find((d) => d.name === current)
  const first =
    focus && active ? active.parts.find((x) => x.line <= focus.start && x.end >= focus.start) : undefined
  const id = trail.at(-1)
  const section = id ? all.flatMap((d) => d.parts).find((x) => x.id === id) : (first ?? active?.parts[0])
  const [references,setReferences]=useState<{doc:ReturnType<typeof parse>;targets:Fragment[]}>()
  const doc = section ? all.find((d) => d.name === section.name) : undefined
  const file = image ? undefined : code ?? doc
  const displayedPath = message ? current : file?.name ?? current
  // Own both scroll axes per file, even when two paths share a blob.
  const fileKey = JSON.stringify([scope, displayedPath, file?.digest])
  const bilingual=useMemo(()=>!!doc&&hasEnglish(doc.md),[doc])
  const body = useMemo(() => (doc && (doc.num || bilingual) ? doc.parts.map((x) => x.body).join('') : (doc?.md ?? '')), [doc,bilingual])
  const lines = useMemo(() => file?.md.split(/\r?\n/) ?? [], [file?.md])
  const exact = focus && !trail.length && focus.path === file?.name ? focus : undefined
  const range = exact ?? { start: section?.line ?? 1, end: section?.end ?? 1 }
  const source = !!code || raw
  const onFind = source && usagePin && visitUsage && find ? (symbol:string,line?:number,column?:number)=>{
    if(inline)panels.showRight()
    find(symbol,line,column)
  } : undefined
  // Paint the first screen before building thousands of interactive spans.
  // Restored scroll offsets and direct jumps need the full document immediately.
  const readyKey=useDeferredValue(fileKey)
  const firstScreen=!!code && !focus && !resume && readyKey!==fileKey
  const tokens = useCode(!firstScreen && source && file ? file.name : "", lines, !!onFind && !code?.pendingSymbols, code?.symbols)
  const [manual,updateManual]=useState<ManualLink[]>([])
  const localLinks=useMemo(()=>manual.filter(row=>row.scope===scope),[manual,scope])
  const {sources,failed}=useInlineSources(usagePin,message?undefined:file,localLinks)
  const navigation=useMemo(()=>({load,open,cross:onAtlasOpen}),[load,open,onAtlasOpen])
  const renderedLines=useMemo(()=>source ? (firstScreen ? lines.slice(0,80) : lines).map((s, i) => (
    <div
      key={i}
      data-line={i + 1}
      data-marked={(exact && !exact.navigation && i + 1 >= exact.start && i + 1 <= exact.end) || undefined}
      data-symbol-line={site?.line === i+1 || undefined}
    >
      <small aria-hidden="true">{i + 1}</small>
      <span data-source-text="">{tokens[i] ?? s}</span>
      {sources.has(i+1)&&<InlineCitations items={sources.get(i+1)!} jump={navigation}/>}
    </div>
  )) : null,
    [source,lines,tokens,exact,site?.line,firstScreen,sources,navigation])
  useLayoutEffect(() => {
    go(previous=>previous.length?[]:previous)
    show(!focus && !!resume?.raw)
    filter('')
    setMenu(false)
  }, [current, focus, message, resume])
  function savePosition(container: HTMLDivElement) {
    if (inline && !message && file)
      remember(scope,'reading',{path:file.name,raw:source,left:container.scrollLeft,top:container.scrollTop})
  }
  function landmarks(container:HTMLDivElement) {
    const top=container.getBoundingClientRect().top
    return [0,...Array.from(container.querySelectorAll('h1,h2,h3,h4,h5,h6'),h=>
      h.getBoundingClientRect().top-top+container.scrollTop),container.scrollHeight]
  }
  function switchLanguage(){
    const container=view.current
    if(container){
      const offsets=landmarks(container)
      let heading=0
      while(heading+2<offsets.length&&offsets[heading+1]<=container.scrollTop+1)heading++
      const fraction=(container.scrollTop-offsets[heading])/Math.max(1,offsets[heading+1]-offsets[heading])
      languageScroll.current={key:fileKey,heading,fraction}
    }
    setLanguage(l=>l==='zh'?'en':'zh')
  }
  function restorePosition(container: HTMLDivElement) {
    const pending=languageScroll.current
    languageScroll.current=undefined
    if(pending?.key===fileKey&&!source){
      const offsets=landmarks(container)
      const i=pending.heading
      if(i+1<offsets.length){
        container.scrollTop=offsets[i]+pending.fraction*(offsets[i+1]-offsets[i])
        return true
      }
    }
    if (!resume || restored.current === resume || focus || id || resume.path !== displayedPath || source !== resume.raw) return false
    restored.current = resume
    container.scrollLeft = resume.left
    container.scrollTop = resume.top
    return true
  }
  useLayoutEffect(() => {
    const container = view.current
    if (!container) return
    // A rendered Markdown document receives its scroll offset after MarkIt finishes.
    if (source && restorePosition(container)) return
    if (source || !id) container.scrollTop = 0
    if (!source) container.scrollLeft = 0
    if (source && (range.start>1 || site?.column)) {
      const row=container.querySelector('[data-line="' + range.start + '"]')
      const token=site?.line===range.start && site.column ? row?.querySelector('[data-column="'+site.column+'"]') : null
      ;(token ?? row)?.scrollIntoView({block:'center',inline:'nearest'})
    }
  }, [fileKey, section?.id, source, range.start, focus])
  useLayoutEffect(() => {
    if (view.current && (!resume || focus || restored.current === resume)) savePosition(view.current)
  }, [fileKey, source, message, focus])
  useLayoutEffect(() => {
    setLinkMessage('')
    return () => { requestId.current++ }
  }, [fileKey, section?.id, source, language, message])
  async function openDocument(path:string, hash:string) {
    if (!paths.includes(path) || !isMarkdown(path)) return
    const ticket = ++requestId.current
    setLinkMessage('正在打开文档…')
    try {
      const target = await load(path)
      if (ticket !== requestId.current) return
      const parsed = parse(target, language)
      const part = hash ? resolve('#'+encodeURIComponent(hash), '', parsed, [parsed]) : parsed.parts[0]
      if (!part) {
        setLinkMessage('找不到链接指向的章节')
        return
      }
      setLinked(old => [...old.filter(item => item.name !== path), target])
      setLinkMessage('')
      jump(part.id)
    } catch {
      if (ticket === requestId.current) setLinkMessage('无法打开链接中的文档，请重试')
    }
  }
  function jump(next: string) {
    if (!section) return
    restored.current = resume
    show(false)
    go((t) => (next === section.id ? t : [...(t.length ? t : [section.id]), next]))
  }
  const directory = (
    <div className="source-files">
      <SourceSearch value={search} change={filter} pin={usagePin} paths={paths}
        visit={visitUsage && ((hit,symbol)=>{
          setMenu(false)
          filter('')
          if(inline)panels.closeDrawer()
          visitUsage(hit,symbol)
        })}/>
      <div className="source-tree-scroll" ref={inline && !menu ? treeView : undefined}
        onScroll={({currentTarget})=>{
          if (inline && !search && !menu)
            remember(scope,'tree',{left:currentTarget.scrollLeft,top:currentTarget.scrollTop})
        }}>
        {tree(search, () => {
          if(inline)panels.closeDrawer()
          setMenu(false)
          filter('')
          go([])
          show(false)
        }, displayedPath)}
      </div>
    </div>
  )
  const hasSymbols=!!(usagePin&&visitUsage&&file&&!message&&!image)
  if (!current)
    return <div className="manual">{message ? message==='读取中…'||message==='读取目录…'?<Loading title={message}/>:<div role="status">{message}</div> : directory}</div>
  return (
    <div className="manual" {...(inline?panels.attributes:{})}>
      {inline && panels.backdrop}
      {inline && directory}
      {inline && panels.handle('left')}
      {inline && hasSymbols && panels.handle('right')}
      <div className="file-view">
      <div className="docbar">
        {inline && panels.toggle('left')}
        <Popover.Root open={menu} onOpenChange={setMenu}>
          <Popover.Trigger asChild>
            <Button className="file-switch-button" aria-label="打开文件">
              <FileText />
              文件
            </Button>
          </Popover.Trigger>
          <Popover.Content className="source-switch" align="start" sideOffset={6}>
            {directory}
          </Popover.Content>
        </Popover.Root>
        {trail.length > 1 && (
          <Button
            aria-label="返回文档"
            onClick={() => {
              show(false)
              go((t) => t.slice(0, -1))
            }}
          >
            <ChevronLeft />
          </Button>
        )}
        <span className="grow" title={displayedPath}>
          {displayedPath}
        </span>
        {!message && file && (
          <>
            {failed&&<span role="status">来源暂时不可用</span>}
            {linkMessage && <span role="status">{linkMessage}</span>}
            <CopySource key={fileKey} text={file.md}/>
            <Ask
              label="总结与关联"
              prompt="请总结附件内容，列出有出处的代码和文档关联，区分推测与已验证关系。"
              attachment={()=>{
                let excerpt=''
                const until=exact||!source?range.end:lines.length
                for(let i=range.start-1;i<until&&excerpt.length<4000;i++){
                  if(i>range.start-1)excerpt+='\n'
                  excerpt+=lines[i].slice(0,4000-excerpt.length)
                }
                const end=range.start+excerpt.split('\n').length-1
                return new File([`${scope} · ${file.name} L${range.start}–${end} · SHA256 ${file.digest}\n`,excerpt],
                  `${file.name.split('/').pop()} · L${range.start}–${end}.txt`,{type:'text/plain'})
              }}
            />
            {bilingual && !source && <Button onClick={switchLanguage}
              aria-label={language==='zh'?'切换到英文':'切换到中文'}>
              <Languages aria-hidden/>{language==='zh'?'English':'中文'}
            </Button>}
            {!code && <Button onClick={() => { restored.current = resume; show(!raw) }}>{raw ? '阅读' : '原文'}</Button>}
          </>
        )}
        {openExternal && (
          <OpenExternal key={displayedPath} path={displayedPath} open={openExternal} />
        )}
        {inline && hasSymbols && panels.toggle('right')}
      </div>
      {message ? (
        message==='读取中…'||message==='读取目录…'?<Loading title={message}/>:<div role="status">{message}</div>
      ) : image ? (
        <SourceImage scope={inline ? scope : undefined} resume={resume} key={fileKey} path={current} image={image} />
      ) : (
        file && (
          <>
            <ManualLinks onLinks={updateManual}
              key={JSON.stringify([file.name, section?.id, range.start, range.end])}
              cite={cite}
              file={file}
              scope={scope}
              paths={paths}
              focus={range}
              load={load}
              visit={(s) => open(s.path, s)}
            />
            <div className="pages" ref={view} key={fileKey} onScroll={e=>savePosition(e.currentTarget)}>
              <AIInlineEdit
                scope={scope}
                path={file.name}
                source={file.md}
                onFind={onFind}
                onCite={(range) => cite.current?.(range)}
                linkContext={{file,load,paths,repo:usagePin?.name}}
                key={source ? 'source' : 'rendered'}
              >
                {source ? (
                  <pre className="rawdoc" onKeyDown={event => {
                    if (!onFind || event.repeat || event.altKey || event.ctrlKey || event.metaKey ||
                        !['Enter',' '].includes(event.key) || !(event.target instanceof HTMLElement)) return
                    const hit=sourceIdentifier(event.target)
                    if (!hit) return
                    event.preventDefault()
                    event.stopPropagation()
                    onFind(hit.symbol,hit.line,hit.column)
                  }}>
                    {renderedLines}
                  </pre>
                ) : doc && section ? (
                  <Body sources={sources} navigation={navigation} line={exact?.start} paths={paths} onOpenDocument={openDocument} onReferences={setReferences} restore={()=>!!view.current && restorePosition(view.current)} doc={doc} all={all} jump={jump} body={body} section={section.id} />
                ) : null}
              </AIInlineEdit>
            </div>
          </>
        )
      )}
      </div>
      {usagePin && visitUsage && file && !firstScreen && !code?.pendingSymbols && !message && !image && (
        <Usages key={site?.symbol ?? ''} pin={usagePin} site={source ? site : undefined} file={code}
          related={<RelatedKnowledge scope={scope} pin={usagePin} file={file} key={fileKey}
            site={source ? site : undefined} load={load} visit={s=>open(s.path,s)}
            references={!source && references?.doc===file ? references.targets : undefined} jump={jump}/>} load={load} visit={(hit,symbol)=>{
            if(inline)panels.closeDrawer()
            visitUsage(hit,symbol)
          }} onClose={inline?()=>{panels.closeRight();onShowOutline?.()}:undefined}
          onSelect={onSelectOutline && (item=>{if(inline)panels.showRight();onSelectOutline(item)})} onBack={onShowOutline}
          explore={(symbol,line,column)=>find?.(symbol,line,column)} />
      )}
    </div>
  )
}

function OpenExternal({ path, open }: { path: string; open: (path: string) => Promise<void> }) {
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState('')
  async function launch() {
    if (busy) return
    setError('')
    setBusy(true)
    try {
      await open(path)
    } catch (e) {
      const reason = e instanceof Error ? e.message : e
      setError(reason === 'STALE' ? '版本已变化' :
        reason === 'FORBIDDEN' ? '未授权访问' :
        reason === 'WRITE' ? '无法保存文件快照' :
        reason === 'BINARY' ? '不支持此文件' : '无法打开文件')
    } finally {
      setBusy(false)
    }
  }
  return (
    <>
      {error && <span role="alert">{error}</span>}
      <Button type="button" disabled={busy} title="使用系统默认应用打开" aria-label="使用系统默认应用打开" onClick={launch}>
        <ExternalLink />
      </Button>
    </>
  )
}

function CopySource({text}: {text: string}) {
  const [label, change] = useState('复制')
  return <Button className="copy-source" type="button" onClick={async () => {
    try { await navigator.clipboard.writeText(text); change('已复制') }
    catch { change('复制失败') }
    window.setTimeout(() => change('复制'), 1600)
  }}><Copy size={14}/>{label}</Button>
}
