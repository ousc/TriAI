import {useEffect,useState} from 'react'
import {KnowledgeView} from '../pages/architecture/KnowledgeView'
import {decodeKnowledge,type Knowledge} from '../pages/architecture/knowledge'
import {ClientDownload} from '../ui/layout/ClientDownload'
import {TriMark} from '../ui/brand/TriMark'
import {Button} from '@/preview/ui/button'
import '../pages/architecture/architecture.css'

async function load(digest:string,signal:AbortSignal){
  if(!/^[a-f0-9]{64}$/.test(digest))throw Error('Invalid atlas digest')
  const bytes=digest.match(/../g)!.map(hex=>parseInt(hex,16))
  const integrity='sha256-'+btoa(String.fromCharCode(...bytes))
  const response=await fetch('./'+digest+'.atlas.gz',{
    signal,integrity,credentials:'omit',mode:'same-origin',redirect:'error',
  })
  if(!response.ok)throw Error('Atlas unavailable')
  const file=await response.blob()
  signal.throwIfAborted()
  return decodeKnowledge(file)
}

export function PublicMap({digest}:{digest:string}){
  const [snapshot,set]=useState<Knowledge>()
  const [failed,fail]=useState(false)
  const [attempt,retry]=useState(0)
  useEffect(()=>{
    const controller=new AbortController()
    const {signal}=controller
    load(digest,signal).then(data=>{if(!signal.aborted)set(data)})
      .catch(()=>{if(!signal.aborted)fail(true)})
    return ()=>controller.abort()
  },[digest,attempt])
  return <main className="public-map" aria-label="TriAI">
    <header><TriMark/>TriAI<ClientDownload/></header>
    {snapshot?<KnowledgeView snapshot={snapshot}/>:failed?
      <div role="alert">仓库地图加载失败<Button variant="outline" onClick={()=>{fail(false);retry(attempt+1)}}>重试</Button></div>:
      <div role="status"><progress aria-label="正在加载仓库地图"/>正在加载仓库地图…</div>}
  </main>
}
