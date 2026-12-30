import {useId,useLayoutEffect,useMemo,useRef,useState} from 'react'
import {Button} from '@/preview/ui/button'
import {MapView} from '../repositories/atlas/RepositoryMap'
import type {Destination} from '../repositories/atlas/atlasModel'
import {InlineCitations} from '../documents/InlineCitations'
import {sourceIndex} from '../documents/inlineSources'
import {entry,parse,hasEnglish} from '../documents/library'
import {Body,resolve} from '../documents/Body'
import type {Jump} from '../documents/InlineCitations'
import '../documents/manual.css'
import type {Knowledge} from './knowledge'
import {ArrowLeft,Network,CodeXml,Layers3,PanelLeft} from 'lucide-react'
import {Input} from '@/preview/ui/input'
import {RepositoryArchitecture} from './RepositoryArchitecture'
import {SourceTree,createFolders} from '../documents/SourceTree'
import {useCode} from '../documents/Code'
import '../repositories/revision-tree.css'
import './knowledge-reader.css'

type Tab='code'|'architecture'|'map'
type Props={snapshot:Knowledge;initialRepo?:string;initialTab?:Tab;initialLocation?:Destination;onBack?:()=>void}
type Page={tab:Tab;dest?:Destination}

function FileTree({paths,current,pick}:{paths:string[];current:string;pick:(path:string)=>void}){
  const [folders]=useState(createFolders)
  const [query,search]=useState('')
  const description=useId()
  useLayoutEffect(()=>{
    const parts=current.split('/')
    folders.set(old=>{
      const next=new Set(old)
      for(let i=1;i<parts.length;i++)next.add(parts.slice(0,i).join('/'))
      return next
    })
  },[current,folders])
  return <aside className="git-source source-files">
    <Input placeholder="查找文件" aria-label="查找文件" value={query} onChange={e=>search(e.target.value)}/>
    <small id={description}>可读文件 · {paths.length.toLocaleString()}</small>
    <div className="source-tree-scroll">
      <SourceTree description={description} paths={paths} folders={folders} current={current} search={query} pick={pick}/>
    </div>
  </aside>
}

export function KnowledgeView({snapshot,initialRepo,initialLocation,initialTab=initialLocation?'code':'map',onBack}:Props){
  const [stack,set]=useState<Page[]>([])
  const tab=stack.at(-1)?.tab??(initialLocation?'code':initialTab)
  const focused=stack.length?stack.at(-1)?.dest:initialLocation
  const repo=focused?.repo??initialRepo
  const grant=snapshot.repositories.find(r=>r.repo===repo)
  const commit=focused?.commit??grant?.commit
  const paths=useMemo(()=>{
    if(!repo||!commit)return []
    const prefix=repo+'/'+commit+'/'
    if(grant?.commit===commit)return grant.files.filter(path=>typeof snapshot.texts[prefix+path]==='string')
    return Object.keys(snapshot.texts).filter(k=>k.startsWith(prefix)).map(k=>k.slice(prefix.length))
  },[snapshot,repo,commit,grant])
  const at=useMemo(()=>{
    if(tab!=='code'||!repo||!commit||focused&&!paths.includes(focused.path))return
    const path=paths.find(p=>/^readme(?:[._-].+)?$/i.test(p))??paths[0]
    return focused??(path?{repo,commit,path,line:1}:undefined)
  },[tab,repo,commit,focused,paths])
  const [tree,showTree]=useState(true)
  const [raw,showRaw]=useState(false)
  const [lang,language]=useState<'zh'|'en'>('zh')
  const [notice,notify]=useState('')
  function navigate(next:Page[]){
    notify('')
    showRaw(false)
    set(next)
  }
  const body=(d:Destination)=>snapshot.texts[[d.repo,d.commit,d.path].join('/')]
  function go(dest:Destination){
    if(typeof body(dest)!=='string')return false
    navigate([...stack,{tab:'code',dest}])
    return true
  }
  const root=useRef<HTMLDivElement>(null)
  const source=useMemo(()=>{
    if(!at)return
    const md=body(at)
    const index=sourceIndex({name:at.repo,commit:at.commit},{name:at.path,md,digest:''},snapshot.links,[])
    const doc=/\.(?:md|markdown|mdown)$/i.test(at.path)?parse({name:at.path,md,digest:''},lang):undefined
    const line=doc?.translations.get(at.line)??at.line
    const section=doc?.parts.find(p=>p.line<=line&&p.end>=line)??doc?.parts[0]
    return {index,lines:md.split('\n'),doc,paths,section,bilingual:!!doc&&hasEnglish(md)}
  },[at,snapshot,lang,paths])
  const painted=useCode(source?.doc&&!raw?'':at?.path??'',source?.lines??[])
  const jump:Jump|undefined=at&&{
    cross:go,load:async path=>entry(path,body({...at,path})),
    open:(path,span)=>go({...at,path,line:span.start,endLine:span.end})
  }
  useLayoutEffect(()=>{
    if(at)root.current?.querySelector('[data-hit]')?.scrollIntoView({block:'center'})
  },[at,raw])
  const back=()=>stack.length?navigate(stack.slice(0,-1)):onBack?.()
  const embedded=!!onBack
  const canViewArchitecture=!!grant&&grant.commit===commit
  const to=(next:Tab)=>{
    if(tab!==next)navigate([...stack,{tab:next,dest:next==='map'?undefined:at??focused}])
  }
  return <div className="knowledge-map" data-embedded={embedded}>
    {embedded&&(initialTab!=='map'||tab!=='map'||stack.length>0)&&<nav className="knowledge-tabs" aria-label="仓库浏览">
      <Button size="sm" variant="ghost" onClick={back}><ArrowLeft/>{stack.length?'返回':'仓库'}</Button>
      {tab!=='map'&&repo&&<strong title={repo}>{repo}</strong>}
      {tab!=='map'&&commit&&<small title={commit}>{commit.slice(0,10)}</small>}
      {tab!=='map'&&<>
        <Button size="sm" variant="ghost" aria-pressed={tab==='code'} onClick={()=>to('code')}><CodeXml/>代码</Button>
        {canViewArchitecture&&<Button size="sm" variant="ghost" aria-pressed={tab==='architecture'} onClick={()=>to('architecture')}><Layers3/>架构</Button>}
      </>}
      <Button size="sm" variant="ghost" aria-pressed={tab==='map'} onClick={()=>to('map')}><Network/>关系图</Button>
    </nav>}
    {(tab==='map'||initialTab==='map'||stack.some(p=>p.tab==='map'))&&<div hidden={tab!=='map'} className="knowledge-overview"><MapView snapshot={snapshot} onOpen={go} readFile={async d=>{
      const text=body(d)
      if(text===undefined)throw Error('此知识包仅收录关联文件的内容')
      return text
    }}/></div>}
    {canViewArchitecture&&(tab==='architecture'||initialTab==='architecture'||stack.some(p=>p.tab==='architecture'))&&
      <div hidden={tab!=='architecture'} className="knowledge-stack">
        <RepositoryArchitecture key={repo} snapshot={snapshot} repo={grant.repo} onOpen={go}/>
      </div>}
    {tab==='code'&&!at&&<p role="status">当前版本未收录文件正文。</p>}
    {at&&source&&jump&&<>
      <div className="ar-row">
        {embedded?<Button size="icon-sm" variant="ghost" aria-label={tree?'收起文件树':'展开文件树'} onClick={()=>showTree(!tree)}><PanelLeft/></Button>:<>
          <Button variant="outline" onClick={back}>返回</Button>
          {stack.length>1&&<Button variant="ghost" onClick={()=>navigate([])}>仓库地图</Button>}
        </>}
        <strong title={at.path}>{!embedded&&at.repo+' / '}{at.path}</strong>{!embedded&&<small title={at.commit}>来源版本 {at.commit.slice(0,10)}</small>}
        {source.doc&&<Button variant="outline" onClick={()=>showRaw(!raw)}>{raw?'预览':'原文'}</Button>}
        {source.bilingual&&!raw&&<Button variant="ghost" onClick={()=>language(lang==='zh'?'en':'zh')}>{lang==='zh'?'English':'中文'}</Button>}
        {notice&&<small role="status">{notice}</small>}
      </div>
      <div className="knowledge-reader">
      {embedded&&tree&&<FileTree key={repo+'/'+commit} paths={paths} current={at.path} pick={path=>go({...at,path,line:1,endLine:undefined})}/>}
      <div className="git-source"><div className="manual">
      {source.doc&&!raw?<div className="knowledge-document pages" key={JSON.stringify(at)}>
        <Body doc={source.doc} all={[source.doc]} body={source.doc.parts.map(p=>p.body).join('')}
          section={source.section?.id} line={at.line} sources={source.index} navigation={jump}
          jump={id=>{
            const part=source.doc?.parts.find(p=>p.id===id)
            if(part)go({...at,line:part.line,endLine:part.end})
          }}
          paths={source.paths} onOpenDocument={(path,hash)=>{
            const file=parse({name:path,md:body({...at,path}),digest:''},lang)
            const part=hash?resolve('#'+encodeURIComponent(hash),'',file,[file]):file.parts[0]
            if(part)go({...at,path,line:part.line,endLine:part.end})
            else notify('未找到链接指向的章节')
          }}/>
      </div>:<div ref={root} className="knowledge-lines">
        {source.lines.map((text,i)=>{
          const items=source.index.get(i+1)
          return <div key={i} data-hit={i+1>=at.line&&i+1<=(at.endLine??at.line)||undefined}><small>{i+1}</small><span>{painted[i]??text}
            {items&&<InlineCitations key={at.commit+at.path+i} items={items} jump={jump}/>}</span></div>
        })}
      </div>}</div></div></div>
    </>}
  </div>
}
