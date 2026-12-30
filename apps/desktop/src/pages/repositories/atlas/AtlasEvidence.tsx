import {useEffect,useState} from 'react'
import {ArrowRight,X} from 'lucide-react'
import {Button} from '@/preview/ui/button'
import {DocumentCitation} from '@/components/kokonutui/ai-citations'
import type {AtlasSnapshot} from '@/api/atlasData'
import type {Selection,Tile} from './atlasCanvas.mjs'
import {categories,endpoints,type Destination,type OpenSource} from './atlasModel'

export type ReadFile=(target:Destination & {signal:AbortSignal})=>Promise<string>
function Excerpt({target,readFile}:{target:Destination;readFile:ReadFile}){
  const [text,set]=useState<string>()
  useEffect(()=>{
    const abort=new AbortController()
    void readFile({...target,signal:abort.signal}).then(value=>{
      if(!abort.signal.aborted)set(value.split('\n',18).join('\n').slice(0,2400))
    }).catch(()=>{if(!abort.signal.aborted)set('')})
    return ()=>abort.abort()
  },[target.repo,target.commit,target.path,readFile])
  return text?<pre>{text}</pre>:<small>{text===undefined?'正在读取文件…':'文件内容暂不可用'}</small>
}

type Props={
  readFile:ReadFile;snapshot:AtlasSnapshot;selection:Selection
  onArchitecture:(repo:string)=>void;onDismiss:()=>void;onEnter:(node:Tile)=>void;onOpen:OpenSource
}
export function AtlasEvidence({snapshot,readFile,selection,onDismiss,onEnter,onOpen,onArchitecture}:Props){
  const [limit,more]=useState(12)
  const [expanded,set]=useState<number>()
  const {items,node}=selection
  const commit=(repo:string)=>snapshot.repositories.find(r=>r.repo===repo)?.commit
  const [blocked,warn]=useState(false)
  function jump(dest:Destination){
    warn(!onOpen({repo:dest.repo,commit:dest.commit,path:dest.path,line:dest.line,endLine:dest.endLine}))
  }
  const file=node?.type==='file'&&node.repo?{repo:node.repo,commit:commit(node.repo)!,path:node.path,line:1}:null
  return <aside className="atlas-evidence git-source" aria-label="关联来源">
    <div className="atlas-evidence-heading">
      <b>{selection.label}</b>
      <Button size="icon-sm" variant="ghost" aria-label="关闭详情" onClick={onDismiss}><X/></Button>
    </div>
    {node&&<div className="atlas-evidence-summary">
      {node.type==='file'&&file?<><small>{file.commit.slice(0,12)}</small>
        <Button size="sm" variant="ghost" onClick={()=>jump(file)}>阅读文件<ArrowRight/></Button></>:
        <><small>{node.n.toLocaleString()} 个文件</small><Button size="sm" variant="ghost" onClick={()=>onEnter(node)}>放大查看<ArrowRight/></Button></>}
    </div>}
    {node?.type==='repo'&&node.repo&&<Button variant="outline" size="sm" onClick={()=>onArchitecture(node.repo!)}>系统架构<ArrowRight/></Button>}
    {file&&<Excerpt target={file} readFile={readFile}/>}
    {blocked&&<p role="status">当前仓库中无法唯一定位这个版本，请检查分支与提交。</p>}
    <small>{items.length?items.length.toLocaleString()+' 条'+'来源':'当前筛选下没有来源'}</small>
    {items.slice(0,limit).map((e,i)=>{
      const {from,to}=endpoints(e)
      const isTarget=node?.repo===to.repo&&(!node.path||to.path===node.path||node.type==='dir'&&to.path.startsWith(node.path))
      const [here,there]=isTarget?[to,from]:[from,to]
      const historical=commit(here.repo)!==here.commit||commit(there.repo)!==there.commit
      const category=e.relation||categories[e.kind]
      const place=(p:Destination)=>p.repo+' / '+p.path+' · L'+p.line+' · '+p.commit.slice(0,10)
      return <article key={i}>
        <small>{category}{e.status==='candidate'?' · 待核对':''}{historical?' · 较早版本':''}</small>
        <Button variant="link" onClick={()=>jump(here)}>{place(here)}</Button>
        <div className="atlas-quote">{here.text}
          <DocumentCitation source={{location:(isTarget?'← ':'')+there.path.split('/').at(-1)+':'+there.line,
            title:category+' · '+place(there),excerpt:there.text}} onOpen={()=>set(expanded===i?undefined:i)}/>
        </div>
        {expanded===i&&<div className="atlas-excerpt">
          <b>{e.resource}</b>
          <Button variant="link" onClick={()=>jump(there)}>{place(there)}</Button>
          <pre>{there.text}</pre>
          {e.kind==='call'&&<small>来自源码调用点，实际运行时的调用目标仍需确认。</small>}
        </div>}
      </article>
    })}
    {limit<items.length&&<Button variant="ghost" onClick={()=>more(limit+12)}>查看更多 · 剩余 {items.length-limit} 条</Button>}
  </aside>
}
