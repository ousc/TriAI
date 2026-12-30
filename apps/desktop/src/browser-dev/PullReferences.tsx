import {useEffect,useState} from 'react'
import {Button} from '@/preview/ui/button'
import type {Changed,Provider} from '../pages/pulls/client'
import type {PullPin} from '../pages/repositories/pullImport'
import {routeTo} from '../navigation/browserRoute'
import {locate} from './pullImport'
import {Discovered} from './CrossReferences'

type Review={targetRepo:string;targetRef:string;target:string;headRepo:string;headRef:string;head:string;base:string}

// The merge base, target tip and fork are distinct even when branch names match.
// Only open a file from an authorized exact revision. These are file references,
// not a claim that an edge is affected by a patch.
function Snapshot({pin,label,path}:{pin:PullPin;label:string;path:string}){
  const [result,set]=useState<Awaited<ReturnType<typeof locate>>|'error'>()
  const [attempt,retry]=useState(0)
  useEffect(()=>{
    let live=true
    set(undefined)
    void locate(pin).then(value=>{if(live)set(value)},()=>{if(live)set('error')})
    return ()=>{live=false}
  },[pin.provider,pin.repo,pin.branch,pin.commit,attempt])
  if(!result)return <small role="status">正在查找{label}…</small>
  if(result==='error')return <Button variant="ghost" onClick={()=>retry(n=>n+1)}>重新读取{label}</Button>
  const repo=result.repo
  if(!repo||!result.exact)return <small>{label} · {pin.commit.slice(0,7)} 尚未收录</small>
  if(repo.includeDirs?.length&&!repo.includeDirs.some(d=>path.startsWith(d+'/')))return <small>{label} · 文件不在索引目录内</small>
  const open=(name:string,id:string|undefined,branch:string,commit:string,file:string,line?:number,end?:number)=>{
    routeTo({page:'repositories',repo:name,id,branch,commit,file,line,end})
    return true
  }
  return <div>
    <Button variant="link" onClick={()=>open(repo.name,repo.repoId,pin.branch,pin.commit,path)}>
      {label} · {pin.commit.slice(0,7)} · 查看源码
    </Button>
    <Discovered name={repo.name} branch={pin.branch} commit={pin.commit} path={path}
      onOpen={p=>open(p.name,p.repoId,p.branch,p.commit,p.path,p.line,p.endLine)}/>
  </div>
}
export function PullReferences({provider,file,review:r}:{provider:Provider;file:Changed;review:Review}){
  const side=(label:string,repo:string,branch:string,commit:string,path:string)=>
    repo&&branch&&commit?<Snapshot key={JSON.stringify([provider,label,repo,branch,commit,path])}
      label={label} pin={{provider,repo,branch,commit}} path={path}/>:null
  const before=!['new','added','created'].includes(file.status)
  return <section className="grid gap-2" aria-label="文件关联">
    <h2>文件关联</h2>
    {before&&r.base!==r.target&&side('共同祖先',r.targetRepo,r.targetRef,r.base,file.previous||file.path)}
    {before&&side('目标分支',r.targetRepo,r.targetRef,r.target,file.previous||file.path)}
    {!['deleted','removed'].includes(file.status)&&side('提交分支',r.headRepo,r.headRef,r.head,file.path)}
  </section>
}
