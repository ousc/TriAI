import {StackReviewPanel} from './StackReviewPanel'
import {useContext,useEffect,useMemo,useState} from 'react'
import {loadAtlasData,type AtlasSnapshot} from '@/api/atlasData'
import {Button} from '@/preview/ui/button'
import {AssistantSession} from '../assistant/Ask'
import type {OpenSource,Pin} from '../repositories/atlas/atlasModel'
import {ComponentStack} from './ComponentStack'
import {stackModel,type StackSource} from './stackModel'

export function RepositoryArchitecture({snapshot,repo,onOpen}:{snapshot:AtlasSnapshot;repo:string;onOpen:OpenSource}){
  const model=useMemo(()=>stackModel(snapshot,repo),[snapshot,repo])
  const [excerpt,show]=useState<StackSource>()
  const [missing,warn]=useState('')
  function openMember(path:string){
    show(undefined)
    const entry=snapshot.repositories.find(r=>r.repo===repo)
    warn(entry?.files.includes(path)&&onOpen({repo,commit:entry.commit,path,line:1})?'':path)
  }
  function visit(source:StackSource){
    warn('')
    const {repo,commit,path,line,endLine}=source
    show(onOpen({repo,commit,path,line,endLine})?undefined:source)
  }
  return <>
    {missing&&<aside role="status" className="stack-source-preview">
      <Button variant="ghost" size="sm" onClick={()=>warn('')}>关闭</Button>
      当前版本未提供完整文件 · {missing}
    </aside>}
    {excerpt&&<aside role="status" className="stack-source-preview">
      <Button variant="ghost" size="sm" onClick={()=>show(undefined)}>关闭</Button>
      <strong>{excerpt.repo} / {excerpt.path} · L{excerpt.line} · {excerpt.commit.slice(0,10)}</strong>
      <p>此版本的完整文件暂不可用，仅显示来源片段。</p>
      <pre>{excerpt.text}</pre>
    </aside>}
    <ComponentStack model={model} onOpen={visit} onFile={openMember} renderReview={item=><StackReviewPanel key={item.id} item={item} snapshot={snapshot} repo={repo} visit={visit}/>}/>
  </>
}

// The live view reads only the active version and the current reader grant.
// Imported packages never supply repositories, links or file access here.
type LiveProps={pin:Pin;files:readonly string[]}&({visit:(path:string,line:number)=>void}|{onOpen:OpenSource})
export function LiveArchitecture(props:LiveProps){
  const {pin,files}=props
  const session=useContext(AssistantSession)
  const {name,commit,branch,url,workspace,repository}=pin
  const [data,set]=useState<AtlasSnapshot>()
  const [failed,fail]=useState(false)
  const [attempt,retry]=useState(0)
  useEffect(()=>{
    if(!commit)return
    const controller=new AbortController()
    set(undefined);fail(false)
    void loadAtlasData({architecture:{repo:name,commit},pins:[{name,commit,branch,url,workspace,repository}],service:session?.service,
      workspace:session?.workspace,signal:controller.signal}).then(result=>{
      if(controller.signal.aborted)return
      if(result.repositories.some(r=>r.repo===name&&r.commit===commit))set(result)
      else fail(true)
    },()=>{if(!controller.signal.aborted)fail(true)})
    return ()=>controller.abort()
  },[name,commit,branch,url,workspace,repository,session,attempt])
  const snapshot=useMemo<AtlasSnapshot>(()=>data??{release:commit,links:[],warnings:[],
    repositories:[{repo:name,commit,files:[...files]}]},[data,name,commit,files])
  if(!commit)return <p role="status">当前分支尚无可查看的版本。</p>
  return <>
    {failed?<div role="status">关联数据暂不可用。{files.length?'当前仅显示文件结构。':''}
      <Button variant="ghost" size="sm" onClick={()=>retry(n=>n+1)}>重新读取</Button></div>:
      !data&&<p role="status">正在读取仓库结构…</p>}
    {(data||failed&&!!files.length)&&<RepositoryArchitecture snapshot={snapshot} repo={name} onOpen={target=>{
      if(target.repo!==name||target.commit!==commit)return false
      if('onOpen' in props)return props.onOpen(target)
      props.visit(target.path,target.line)
      return true
    }}/>}
  </>
}
