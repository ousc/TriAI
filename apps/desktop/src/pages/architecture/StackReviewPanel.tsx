import {useEffect,useMemo,useRef,useState} from 'react'
import {Button} from '@/preview/ui/button'
import type {AtlasSnapshot} from '@/api/atlasData'
import {bindTurn,turnSettings,useSelection} from '../assistant/provider-state'
import {useCatalog} from '../assistant/modelCatalog'
import {acp} from '../assistant/acp'
import type {StackItem,StackSource} from './stackModel'
import {inputId,prepareReview,payload,replay,review,type Task} from './stackReview'

type Visit=(source:StackSource)=>void
export function StackReviewPanel({snapshot,repo,item,visit}:{snapshot:AtlasSnapshot;repo:string;item:StackItem;visit:Visit}){
  const [expanded,toggle]=useState(false)
  const task=useMemo(()=>prepareReview(snapshot,repo,item),[snapshot,repo,item])
  if(!task||import.meta.env.MODE==='web')return null
  return <details onToggle={e=>toggle(e.currentTarget.open)}><summary>Agent 职责与分组建议</summary>
    {expanded&&<Review task={task} visit={visit}/>}
  </details>
}
function Review({task,visit}:{task:Task;visit:Visit}){
  const [record,save]=useState<ReturnType<typeof replay>>()
  const [key,set]=useState('')
  const [status,note]=useState('')
  const active=useRef<AbortController|null>(null)
  const selected=useSelection()
  const agent=useCatalog().agents.find(a=>a.enabled&&a.id===selected.provider)
  const model=agent?.ids[selected.model||agent.current]
  useEffect(()=>{
    let live=true
    save(undefined);set('');note('')
    void inputId(task).then(id=>{
      if(!live)return
      save(replay(task,id,localStorage))
      set(id)
    }).catch(()=>{if(live)note('无法确认上次结果，已保留原有架构。')})
    return ()=>{live=false;const current=active.current;active.current=null;current?.abort()}
  },[task,model,selected])
  async function run(){
    if(!agent||!model||active.current)return
    const control=new AbortController()
    const signal=control.signal
    bindTurn(signal,true)
    const bound=turnSettings(signal)
    if(bound.modelId!==model||bound.unavailable||bound.api||!bound.readOnly)return
    active.current=control
    note('正在核对…')
    const timer=setTimeout(()=>control.abort(),60000)
    signal.onabort=()=>{if(active.current===control){active.current=null;note('核对已中止，保留原有架构。')}}
    try{
      const result=await review(task,key,{provider:agent.id,model,effort:bound.effort},signal,async(skillText,prompt)=>{
        let answer=''
        await acp(agent.id,{evidenceOnly:true,skillText,prompt,history:[],signal,approvalSignal:signal,
          desktop:async()=>{throw Error('禁止工具调用')},onTool:()=>{},onText:t=>{answer=t}})
        return answer
      },localStorage)
      if(!signal.aborted){save(result);note('')}
    }catch{if(!signal.aborted)note('未取得可用建议，保留原有架构。')}
    finally{clearTimeout(timer);if(active.current===control)active.current=null}
  }
  if(record){
    const {result:{role,source,peer},reviewer}=record
    return <>
      <p>{reviewer.model} · {source?'建议待核对':'材料不足，暂无建议'}</p>
      {source&&<Button variant="ghost" title={source.path} onClick={()=>visit(source)}><span>{role||task.name}</span><small>来源 L{source.line}</small></Button>}
      {peer&&<Button variant="ghost" title={peer.source.path} onClick={()=>visit(peer.source)}><span>同组 · {peer.name}</span><small>来源 L{peer.source.line}</small></Button>}
    </>
  }
  if(status)return <><p role="status">{status}</p>{active.current&&<Button variant="ghost" onClick={()=>active.current?.abort()}>取消</Button>}</>
  if(!agent||!model)return <p>请在对话中选择可用的本机 Agent。</p>
  if(payload(task).length>4800)return <p>来源片段过长，本次不发送。</p>
  return <>
    <p>将以下片段发给 {agent.name} · {model}，仅供核对，不改变架构。</p>
    <details><summary>查看发送内容</summary><pre style={{whiteSpace:'pre-wrap',overflowWrap:'anywhere'}}>{payload(task)}</pre></details>
    <Button variant="ghost" disabled={!key} onClick={run}>发送并获取建议</Button>
  </>
}
