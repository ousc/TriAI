import {useLayoutEffect,useMemo,useRef,useState} from 'react'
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

export function KnowledgeView({snapshot}:{snapshot:Knowledge}){
  const [stack,set]=useState<Destination[]>([])
  const at=stack.at(-1)
  const [raw,showRaw]=useState(false)
  const [lang,language]=useState<'zh'|'en'>('zh')
  const [notice,notify]=useState('')
  function navigate(next:Destination[]){
    notify('')
    showRaw(false)
    set(next)
  }
  const body=(d:Destination)=>snapshot.texts[[d.repo,d.commit,d.path].join('/')]
  function go(dest:Destination){
    if(typeof body(dest)!=='string')return false
    navigate([...stack,dest])
    return true
  }
  const root=useRef<HTMLDivElement>(null)
  const source=useMemo(()=>{
    if(!at)return
    const md=body(at)
    const index=sourceIndex({name:at.repo,commit:at.commit},{name:at.path,md,digest:''},snapshot.links,[])
    const doc=/\.(?:md|markdown|mdown)$/i.test(at.path)?parse({name:at.path,md,digest:''},lang):undefined
    const prefix=at.repo+'/'+at.commit+'/'
    const paths=doc?Object.keys(snapshot.texts).filter(key=>key.startsWith(prefix)).map(key=>key.slice(prefix.length)):[]
    const line=doc?.translations.get(at.line)??at.line
    const section=doc?.parts.find(p=>p.line<=line&&p.end>=line)??doc?.parts[0]
    return {index,lines:md.split('\n'),doc,paths,section,bilingual:!!doc&&hasEnglish(md)}
  },[at,snapshot,lang])
  const jump:Jump|undefined=at&&{
    cross:go,load:async path=>entry(path,body({...at,path})),
    open:(path,span)=>go({...at,path,line:span.start,endLine:span.end})
  }
  useLayoutEffect(()=>{
    if(at)root.current?.querySelector('[data-hit]')?.scrollIntoView({block:'center'})
  },[at,raw])
  return <div className="knowledge-map">
    <div hidden={!!at}><MapView snapshot={snapshot} onOpen={go} readFile={async d=>{
      const text=body(d)
      if(text===undefined)throw Error('此知识包仅收录关联文件的内容')
      return text
    }}/></div>
    {at&&source&&jump&&<>
      <div className="ar-row">
        <Button variant="outline" onClick={()=>navigate(stack.slice(0,-1))}>返回</Button>
        {stack.length>1&&<Button variant="ghost" onClick={()=>navigate([])}>仓库地图</Button>}
        <strong>{at.repo} / {at.path}</strong><small title={at.commit}>来源版本 {at.commit.slice(0,10)}</small>
        {source.doc&&<Button variant="outline" onClick={()=>showRaw(!raw)}>{raw?'预览':'原文'}</Button>}
        {source.bilingual&&!raw&&<Button variant="ghost" onClick={()=>language(lang==='zh'?'en':'zh')}>{lang==='zh'?'English':'中文'}</Button>}
        {notice&&<small role="status">{notice}</small>}
      </div>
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
          return <div key={i} data-hit={i+1===at.line||undefined}><small>{i+1}</small><span>{text}
            {items&&<InlineCitations key={at.commit+at.path+i} items={items} jump={jump}/>}</span></div>
        })}
      </div>}</div></div>
    </>}
  </div>
}
