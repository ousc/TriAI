import {BrowserNavigation} from '../../navigation/useSessionTab'
import {routeTo,sourceLocation,useBrowserRoute} from '../../navigation/browserRoute'
import {workspaceBrowser} from '@/api/workspaceBrowser'
import { useContext, startTransition, useCallback, useLayoutEffect, useEffect, useId, useState, useRef } from 'react'
import { Code2, X, GitBranch } from 'lucide-react'
import {treeBodies} from './treeBodies'
import { bodies, type Site } from './usageBody'
import { defaultSymbol, type Usage } from './Usages'
import { anchor, isMarkdown as md, type Span } from './linkStore'
import { Modal } from '../../components/ui/Modal'
import { Button } from '../../components/ui/Button'
import { createFolders, SourceTree } from './SourceTree'
import Documents from './Documents'
import {warmPaint} from './paintClient'
import { fileOutline } from './outline'
import { sourceTargets } from './sourceTargets'
import {clearSite,expandedFolders,lastReading,lastSite,remember,rememberSite,type Reading} from './sourceSession'
import { entry, type FileEntry } from './library'
import {warmNavigation,enrichFile} from './navigationIndex'
import '../repositories/revision-tree.css'

type Pin = { onAtlasOpen?:import('./inlineSources').OpenSource; authorizedHead?:string; jump?:{path:string;line:number;endLine?:number}; name: string; url?: string; commit: string; branch?: string; repository?: string; workspace?: string }
async function invokeSource(
  { name, commit, repository, workspace, url, branch, authorizedHead }: Pin,
  path: string | null,
  action: 'source' | 'open-source',
  preview:boolean|'symbols'=false,
  folder?:string,
  retry=true,
) {
  if (authorizedHead && (action !== 'source' || !branch)) throw Error('FORBIDDEN')
  if (action === 'open-source' && !path) throw Error('FORBIDDEN')
  if (
    (workspace !== undefined || repository !== undefined) &&
    (!workspace || !repository || repository !== name)
  )
    throw Error()
  const bridge = (
    window as Window & { __TAURI_INTERNALS__?: { invoke: (op: string, args: object) => Promise<unknown> } }
  ).__TAURI_INTERNALS__
  const args = { name, commit, path, repository, workspace, branch }
  if (bridge && authorizedHead) throw Error('FORBIDDEN')
  if (bridge)
    return bridge.invoke(action === 'source' ? 'triai_browse_source' : 'triai_open_source_file', args)
  if (!workspaceBrowser) throw Error('UNAVAILABLE')
  if(action==='open-source'&&import.meta.env.MODE==='web'&&path){
    const file=await invokeSource({name,commit,url,branch},path,'source',true) as {body:string;image?:string}
    const a=document.createElement('a')
    const blob=file.image??URL.createObjectURL(new Blob([file.body],{type:'text/plain'}))
    a.href=blob;a.download=path.split('/').pop()??'source';a.click()
    if(!file.image)setTimeout(()=>URL.revokeObjectURL(blob),10000)
    return true
  }
  const response = await fetch('/__triai/' + action, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json', 'x-triai-dev': '1' },
    body: JSON.stringify({ ...args, url, branch, folder, ...(preview==='symbols'?{symbolsOnly:true}:preview?{preview:true}:{}), ...(authorizedHead?{commit:authorizedHead,compare:commit}:{}) }),
  })
  const data = await response.json()
  if(data?.error==='FORBIDDEN'&&retry&&import.meta.env.MODE==='web'&&url&&!authorizedHead&&!workspace&&action==='source'){
    const {localRepositories}=await import('../../browser-dev/local')
    const {directoryKey}=await import('../../api/directoryScope')
    const matches=(await localRepositories()).filter(row=>row.url&&directoryKey(row.name,row.url)===directoryKey(name,url))
    if(matches.length!==1)throw 'FORBIDDEN'
    const row=matches[0]
    if(!row.branches.some(b=>b.commit===commit&&(!branch||branch===b.name)))throw 'STALE'
    const target=path??folder
    if(target&&target!=='/'&&row.includeDirs?.length&&!row.includeDirs.some(d=>
      target.startsWith(d+'/')||(!path&&(d===target||d.startsWith(target+'/')))))throw 'OUT_OF_SCOPE'
    return invokeSource({name:row.name,url:row.url,commit,branch},path,action,preview,folder,false)
  }
  if (typeof data?.error === 'string') throw data.error
  if (!response.ok) throw Error('UNAVAILABLE')
  return data.result as unknown
}

async function request(pin: Pin, path: string | null, preview=false, folder?:string) {
  const { commit, workspace, repository } = pin
  const result = (await invokeSource(pin, path, 'source',preview,folder)) as {
    lazy?:boolean
    digest?:string
    deferred?:boolean
    plan?:import('./callPlan').Plan
    symbols?:FileEntry['symbols']
    image?: string | null
    workspace?: string
    repository?: string
    commit: string
    files: string[]
    path: string
    body: string
  }
  if (
    result.commit !== commit ||
    result.workspace !== workspace ||
    result.repository !== repository ||
    (path === null ? !Array.isArray(result.files) : result.path !== path || typeof result.body !== 'string')
  )
    throw Error()
  if (result.image != null && (
    path === null || result.body !== '' || typeof result.image !== 'string' ||
    !/^data:image\/(?:png|jpeg|webp|gif|bmp|avif|x-icon|vnd\.microsoft\.icon|svg\+xml);base64,[A-Za-z0-9+/]+={0,2}$/.test(result.image)
  )) throw Error('BINARY')
  return result
}

export function SourceButton(pin: Pin) {
  const [open, set] = useState(false)
  return (
    <>
      <Button
        type="button"
        aria-label={'浏览源码 ' + pin.name}
        onClick={(e) => {
          e.stopPropagation()
          set(true)
        }}
      >
        <Code2 />
        源码
      </Button>
      {open && <Viewer key={JSON.stringify(pin)} pin={pin} close={() => set(false)} />}
    </>
  )
}

type OnFiles = (files: readonly string[]) => void
export function RepositorySource({pin, onFiles}: {pin: Pin; onFiles?: OnFiles}) {
  return <section className="git-source repo-source" aria-label={pin.name+' 源码'}>
    <Viewer key={JSON.stringify({...pin,jump:undefined})} pin={pin} onFiles={onFiles}/>
  </section>
}

function Viewer({ pin, close, onFiles }: { pin: Pin; close?: () => void; onFiles?: OnFiles }) {
  const route=useBrowserRoute()
  const routed=useContext(BrowserNavigation)&&!close&&!pin.authorizedHead&&route.get('commit')===pin.commit&&route.get('repo')===pin.name
  const fileRoute=routed?sourceLocation(route):undefined
  const fileKey=JSON.stringify(fileRoute)
  const lastRoute=useRef<string|undefined>(undefined)
  useEffect(warmPaint,[])
  const [site, find] = useState<Site>()
  const filesCallback = useRef(onFiles)
  filesCallback.current = onFiles
  const scope=JSON.stringify(
    pin.workspace ? [pin.workspace, pin.repository, pin.commit] : pin.url ? ['url', pin.url, pin.commit] : [pin.name, pin.commit],
  )
  const [resume,restore]=useState<Reading>()
  const [lazy,setLazy]=useState(false)
  const [paths, list] = useState<string[]>([])
  const [blobs, cache] = useState<FileEntry[]>([])
  const [current, select] = useState('')
  const [message, status] = useState('读取目录…')
  const [folders] = useState(createFolders)
  const toggle = folders.set
  const [image, setImage] = useState<string>()
  const [code, show] = useState<FileEntry>()
  const [focus, point] = useState<Span & {navigation?:boolean}>()
  useLayoutEffect(() => {
    if (!close && code && site && current===code.name) rememberSite(scope,code,site)
  },[close,code,site,scope,current])
  const seq = useRef(0)
  useEffect(() => {
    if (close || pin.authorizedHead) return
    const items=code && !code.pendingSymbols ? fileOutline(code).map(item=>({...item,symbol:item.name})) : []
    window.dispatchEvent(new CustomEvent('triai:atlas-outline',{detail:{path:code?.name ?? '',items}}))
  },[code,close])
  function showOutline(){
    if (!close && code) clearSite(scope,code)
    find(undefined)
  }
  function recordLine(path:string,line:number){
    if(!routed)return
    lastRoute.current=JSON.stringify({path,line})
    routeTo({file:path,line,end:undefined})
  }
  function selectOutline({symbol,line,column}:Required<Site>){
    if (!code || !Number.isSafeInteger(line) || line<1 || !Number.isSafeInteger(column) || column<1) return
    const targets=sourceTargets(code.name,code.md.split(/\r?\n/),code.symbols)
    if(!targets.get(line)?.some(token=>token.column===column&&token.name===symbol))return
    const ticket=++seq.current
    restore(undefined)
    recordLine(code.name,line)
    find({symbol,line,column})
    void anchor(code,line,line).then(span=>{
      if (seq.current===ticket) point({...span,navigation:true})
    }).catch(()=>{if(seq.current===ticket) status('无法定位符号')})
  }
  function visitUsage(hit:Usage,symbol:string){
    // Keep the current pinned buffer mounted when navigating within it.
    if(code && current===code.name && hit.path===current &&
       code.md.split(/\r?\n/)[hit.line-1]?.startsWith(symbol,hit.column-1)){
      const ticket=++seq.current
      restore(undefined)
      recordLine(current,hit.line)
      find({symbol,line:hit.line,column:hit.column})
      void anchor(code,hit.line,hit.line).then(span=>{
        if(seq.current===ticket)point({...span,navigation:true})
      }).catch(()=>{if(seq.current===ticket)status('无法定位符号')})
      return
    }
    void read(hit.path,undefined,undefined,{hit,symbol,line:hit.line})
  }
  const pendingFolders=useRef(new Set<string>())
  const expand=useCallback(async(folder:string)=>{
    if(!lazy||pendingFolders.current.has(folder))return
    pendingFolders.current.add(folder)
    try{
      const result=await request(pin,null,false,folder==='/'?undefined:folder)
      if(folder==='/'){
        list(result.files)
        setLazy(false)
        filesCallback.current?.(result.files)
      }else{
        list(old=>[...new Set([...old,...result.files])])
      }
    }catch{
      pendingFolders.current.delete(folder)
      status('无法读取目录，请重试')
    }
  },[lazy,pin.name,pin.url,pin.branch,pin.commit])
  const handledJump = useRef<Pin['jump']>(undefined)
  const interacted = useRef(false)
  const description = useId()
  useEffect(() => {
    let live = true
    const start = setTimeout(() => {
      void request(pin, null,false,import.meta.env.MODE==='web'?'':undefined)
        .then((r) => {
          if (!live) return
          setLazy(!!r.lazy)
          if(!close)toggle(expandedFolders(scope,r.files))
          list(r.files)
          filesCallback.current?.(r.files)
          status(r.files.length?'':'此提交没有可浏览的文件')
        })
        .catch((e) => {
          if (live)
            status(
              e === 'CANCELLED'
                ? '已取消'
                : e === 'STALE'
                  ? '仓库已变化，请重新打开这个版本'
                  : e === 'FORBIDDEN'
                    ? import.meta.env.MODE==='web'?'无法访问该版本，请检查仓库和读取权限':'请重新授权访问这个仓库'
                    : '读不到这个版本，请同步仓库后重试',
            )
        })
    }, 0)
    return () => {
      live = false
      clearTimeout(start)
      seq.current++
    }
  }, [pin.name, pin.commit, pin.workspace, pin.repository, pin.url])
  useEffect(() => {
    if (close || !paths.length) return
    if(routed&&!fileRoute&&lastRoute.current){
      lastRoute.current=undefined
      ++seq.current
      select('')
      show(undefined)
      find(undefined)
      setImage(undefined)
      status('')
      return
    }
    if(fileRoute&&fileKey!==lastRoute.current){
      lastRoute.current=fileKey
      const {path,line,endLine}=fileRoute
      void read(path,undefined,undefined,line?{line,endLine}:undefined,true)
      return
    }
    const fresh=pin.jump && pin.jump!==handledJump.current
    handledJump.current=pin.jump
    if (fresh && pin.jump) {
      const {path,line,endLine}=pin.jump
      if (!lazy && !paths.includes(path)) {
        ++seq.current
        interacted.current=true
        find(undefined)
        show(undefined)
        setImage(undefined)
        select(path)
        status('此提交中找不到该文件')
      } else if (Number.isSafeInteger(line) && line>0) {
        void read(path,undefined,undefined,{line,endLine})
      } else void read(path)
      return
    }
    if (current || interacted.current) return
    const saved=lastReading(scope,paths)
    if(saved){
      void read(saved.path,undefined,saved)
      return
    }
    const readme = paths.find((path) => /^readme\.md$/i.test(path))
    if (readme) void read(readme)
  }, [paths,pin.jump,fileKey])
  useEffect(() => {
    if (close || pin.authorizedHead) return
    function visit(event: Event) {
      const detail = (event as CustomEvent).detail
      if (!detail || (!lazy && !paths.includes(detail.path))) return
      const {path, line} = detail
      if (Number.isSafeInteger(line) && line > 0) {
        const explore = typeof detail.symbol==='string' && detail.symbol.length<=256 &&
          /^[$_\p{ID_Start}][$\p{ID_Continue}]*$/u.test(detail.symbol) ? detail.symbol : undefined
        const column=Number.isSafeInteger(detail.column) && detail.column>0 ? detail.column : undefined
        if (explore && column && path===code?.name && !detail.upward) {
          selectOutline({symbol:explore,line,column})
          return
        }
        void read(path, undefined, undefined, {line, column, explore, upward:detail.upward===true})
      }
      else void read(path)
    }
    window.addEventListener('triai:atlas-visit', visit)
    window.addEventListener('triai:atlas-show-outline', showOutline)
    return () => {
      window.removeEventListener('triai:atlas-visit', visit)
      window.removeEventListener('triai:atlas-show-outline', showOutline)
    }
  }, [paths, close, blobs, code])
  useEffect(()=>pin.authorizedHead||lazy?undefined:warmNavigation(pin,paths,path=>request(pin,path)),
    [paths,pin.name,pin.url,pin.branch,pin.commit,pin.workspace,pin.repository])
  const load = useCallback(async (path: string) => {
    if (!lazy && !paths.includes(path)) throw Error('未授权路径')
    const result = await request(pin, path)
    if (result.image) throw Error('BINARY')
    return entry(path, result.body)
  },[paths,pin.name,pin.url,pin.branch,pin.commit,pin.workspace,pin.repository])
  async function read(path: string, focus?: Span, saved?:Reading, usage?: {line: number; endLine?:number; column?:number; hit?: Usage; symbol?: string; explore?:string; upward?:boolean},fromRoute=false) {
    if(routed&&!fromRoute){
      const line=usage?.line??focus?.start
      const end=usage?.endLine??focus?.end
      const automatic=!current&&!fileRoute&&!usage&&!focus&&(!!saved||/^readme\.md$/i.test(path))
      lastRoute.current=JSON.stringify({path,line:line??0,endLine:end})
      routeTo({file:path,line,end,tab:automatic?route.get('tab')??undefined:undefined},automatic)
    }
    interacted.current = true
    const ticket = ++seq.current
    // Commit the new path and its content together for fast reads.
    let selected=false
    const begin=()=>{
      if(selected)return
      selected=true
      if (!usage?.symbol || md(path)) find(undefined)
      restore(saved)
      point(focus)
      select(path)
      show(undefined)
      setImage(undefined)
      status('')
    }
    const loading=setTimeout(()=>{if(seq.current===ticket){begin();status('读取中…')}},150)
    try {
      if (!lazy && !paths.includes(path)) throw Error('FORBIDDEN')
      const result = await request(pin, path,!usage&&!focus)
      if (seq.current !== ticket) return
      if (result.image) {
        begin()
        if (focus || usage) throw Error('STALE')
        find(undefined)
        setImage(result.image)
        status('')
        return
      }
      const source:FileEntry = result.deferred && result.digest && /^[a-f0-9]{64}$/.test(result.digest)
        ? {name:path,md:result.body,digest:result.digest} : await entry(path, result.body)
      if (seq.current !== ticket) return
      begin()
      if(Array.isArray(result.symbols))source.symbols=result.symbols
      if (usage) {
        const {hit, symbol} = usage
        const line = source.md.split(/\r?\n/)[usage.line - 1]
        if (line === undefined || (hit && symbol && !line.startsWith(symbol, hit.column - 1))) throw Error('STALE')
        const end=usage.endLine ?? usage.line
        const span = line.trim() || end>usage.line ? await anchor(source, usage.line, end) : undefined
        if (seq.current !== ticket) return
        point(span && {...span,navigation:!!(usage.symbol || usage.explore)})
      }
      if (focus && (source.digest !== focus.digest || path !== focus.path)) throw Error('STALE')
      if (usage || focus) {
        toggle(previous => {
          const next = new Set(previous)
          for (let i = path.indexOf('/'); i >= 0; i = path.indexOf('/', i + 1)) next.add(path.slice(0, i))
          return next
        })
      }
      if (seq.current !== ticket) return
      if (!md(path)) {
        if (usage?.hit && usage.symbol) {
          find({symbol:usage.symbol,line:usage.line,column:usage.hit.column})
        } else if (usage?.explore && usage.upward) {
          const parsed=await treeBodies(source).catch(()=>[])??bodies(source)
          if(seq.current!==ticket)return
          const owners=parsed.filter(row=>row.calls.some(call =>
            call.line===usage.line && call.symbol===usage.explore &&
            (usage.column===undefined||call.column===usage.column)))
          const owner=owners.length===1 ? owners[0].head : undefined
          find(owner ? {symbol:owner.name,line:owner.line,column:owner.column} : undefined)
        } else if (usage?.explore) {
          find({symbol:usage.explore,line:usage.line,column:usage.column})
        } else {
          const restored = saved && !close && !focus && !usage ? lastSite(scope,source) : undefined
          const targetLine=usage?.line ?? focus?.start
          find(restored ?? (targetLine ? defaultSymbol(source.md,targetLine,source.name) : undefined))
        }
        if(result.deferred)source.pendingSymbols=true
        show(source)
        status('')
        if(result.deferred){
          void invokeSource(pin,path,'source','symbols').catch(()=>undefined).then(value=>{
            if(seq.current!==ticket)return
            const full=value as {digest:string;commit:string;path:string;symbols?:FileEntry['symbols']}|undefined
            const symbols=full?.digest===source.digest && full.commit===pin.commit && full.path===path &&
              Array.isArray(full.symbols)?full.symbols:undefined
            startTransition(()=>show(previous=>previous===source?{...source,pendingSymbols:false,symbols}:previous))
          })
        }else if (!pin.authorizedHead) void enrichFile(pin,source).then(enriched=>{
          if(enriched&&seq.current===ticket)show(previous=>previous===source?enriched:previous)
        }).catch(()=>{})
        return
      }
      // Open the requested document immediately. Populate the chapter
      // citation index independently, without blocking this first paint.
      clearTimeout(loading)
      cache((old) => [source, ...old.filter((x) => x.name !== path)])
      status('')
      const rows: FileEntry[] = []
      // Resolve numbered cross-references in the same committed directory.
      const dir = path.slice(0, path.lastIndexOf('/') + 1)
      const siblings = paths.filter(
        (x) =>
          x !== path && x.startsWith(dir) && /^Chapter_(\d+|Appendix)_[^/]+\.md$/i.test(x.slice(dir.length)),
      )
      if (/^Chapter_/.test(path.slice(dir.length))) {
        for (const name of siblings) {
          if (seq.current !== ticket) return
          if (blobs.some((x) => x.name === name)) continue
          try {
            rows.push(await load(name))
          } catch {
            /* Unavailable targets stay unlinked. */
          }
        }
      }
      if (seq.current !== ticket || !rows.length) return
      cache((old) => [...rows, ...old.filter((x) => !rows.some((r) => r.name === x.name))])
    } catch (e) {
      if (seq.current === ticket) {
        begin()
        const reason = e instanceof Error ? e.message : e
        status(reason === 'BINARY' ? '这个文件无法按文本预览' : reason === 'LIMIT' ? '文件太大，无法预览' :
          reason === 'OUT_OF_SCOPE' ? '该文件不在当前仓库的索引目录内' : reason === 'STALE' ? '文件版本已变化，请重新打开' : reason === 'FORBIDDEN' ? import.meta.env.MODE==='web'?'无法访问该版本，请检查仓库和读取权限':'请重新授权访问这个仓库' : '读不到文件，请重新打开仓库')
      }
    }finally{clearTimeout(loading)}
  }
  const content = (
      <Documents inline={!close}
        usagePin={pin.authorizedHead?undefined:pin}
        onAtlasOpen={pin.onAtlasOpen}
        site={site}
        onSelectOutline={selectOutline}
        onShowOutline={showOutline}
        find={(symbol,line,column)=>find({symbol,line,column})}
        visitUsage={visitUsage}
        scope={scope}
        resume={resume}
        blobs={blobs}
        current={current}
        tree={(query, picked, displayedPath) => (
          <SourceTree description={description} paths={paths} current={displayedPath} folders={folders}
            expand={lazy?expand:undefined} search={query} pick={path => {picked(); void read(path)}}
            persist={close ? undefined : expanded => remember(scope, 'expanded', expanded)} />
        )}
        message={message}
        image={image}
        openExternal={pin.authorizedHead?undefined:async (path) => {
          if (!lazy && !paths.includes(path)) throw Error('FORBIDDEN')
          if ((await invokeSource(pin, path, 'open-source')) !== true) throw Error('UNAVAILABLE')
        }}
        code={code}
        focus={focus}
        open={read}
        load={load}
        paths={paths}
      />
  )
  if (!close) return <><span className="sr-only" id={description}>{pin.name}</span>{content}</>
  return (
    <Modal title="源码" close={close} className="git-source">
      <div className="docbar" id={description}>
        <Code2 />
        <strong>{pin.name}</strong>
        <GitBranch />
        {pin.branch}
        <code title={pin.commit}>{pin.commit.slice(0, 12)}</code>
        <span className="grow" />
        <Button aria-label="关闭源码" onClick={close}>
          <X />
        </Button>
      </div>
      {content}
    </Modal>
  )
}

export {request as readPinnedSource}
