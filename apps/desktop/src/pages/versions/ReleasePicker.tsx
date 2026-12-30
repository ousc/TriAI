import {Button as UiButton} from '../../components/ui/Button'
import {Disclosure} from '../../components/ui/Disclosure'
import { useEffect, useMemo, useState, useSyncExternalStore } from 'react'
import {ArrowRight, History, RefreshCw} from 'lucide-react'
import type { LocalInput, LocalOutput } from '../../api/local.generated'
import { ServiceError } from '../../api/contracts'
import { createRequests } from '../../api/requests'
import { navigate, type Route } from '../../navigation/routes'
import { Notice } from '../../ui/Controls'
import { Feedback } from '../../ui/feedback/Feedback'

import {RepositoryPages,pageSize,pageStart} from '../repositories/RepositoryPages'

function Dependencies({items}:{items:readonly string[]}) {
  const [page,showPage]=useState(0)
  const start=Math.min(page,pageStart(items.length-1))
  const label='依赖 · '+items.length+' 项'
  const rows=items.slice(start,start+pageSize).map(value=><p key={value}>{value}</p>)
  if(items.length<=pageSize)return <><p>{label}</p>{rows}</>
  return <Disclosure label={label}>
    {rows}
    <RepositoryPages start={start} total={items.length} show={showPage}/>
  </Disclosure>
}

export type Details = {commit:string; profile:string; dependencies:readonly string[];repository?:string;overlay?:boolean} | {unavailable:true}
export interface HistoryHost {
  history(request:LocalInput['history'], signal:AbortSignal):Promise<LocalOutput['history'] & {
    workspace:string; details:ReadonlyMap<string, Details>
  }>
  subscribe(workspace:string, notify:(head:string) => void,release?:string,missing?:()=>void):() => void
}

export function ReleasePicker({host,route,lazy=false,unavailable=false}: {
  host:HistoryHost; route:Route & {context:NonNullable<Route['context']>};lazy?:boolean;unavailable?:boolean
}) {
  const {workspace,release} = route.context
  const [head,setHead] = useState<string>()
  const [dismissed,dismiss]=useState<string>()
  const [missing,markMissing]=useState(false)
  const [requested,request] = useState(!lazy)
  const [revision,refresh] = useState(0)
  const query = useMemo(()=>createRequests<[string,Details]>(
    JSON.stringify(['history',workspace,release,revision]),
    async (cursor,signal)=>{
      const page = await host.history(cursor===undefined ? {workspace} : {workspace,cursor},signal)
      if (page.workspace !== workspace || page.releases.some(id => !id || !page.details.has(id))
          || new Set(page.releases).size!==page.releases.length)
        throw new ServiceError('BAD_FRAME')
      return {items:page.releases.map(id=>[id,page.details.get(id)!] as [string,Details]),
        next_cursor:page.next_cursor,coverage:'complete'}
    }, ([id])=>id
  ),[host,workspace,release,revision])
  const {rows,cursor,busy,failure}=useSyncExternalStore(query.subscribe,query.snapshot)
  const denied=failure==='FORBIDDEN'||failure==='UNAUTHORIZED'
  useEffect(()=>{
    if(!requested)return
    void query.more()
    return query.cancel
  },[query,requested])
  useEffect(()=>{
    setHead(undefined)
    dismiss(undefined)
    markMissing(false)
    if (denied||unavailable) return
    let active=true
    const stop=host.subscribe(workspace,value=>{
      if(!active)return
      setHead(value)
      if(value)dismiss(previous=>previous===value?previous:undefined)
    },release,()=>{
      if(!active)return
      setHead(undefined)
      markMissing(true)
      refresh(n=>n+1)
    })
    return ()=>{active=false;stop()}
  },[host,workspace,release,denied,unavailable])
  function choose(selected: string) {
    query.cancel()
    navigate({page:route.page,context:{workspace,release:selected}})
  }
  // The native cursor is consumed even if a reply is lost. Always establish
  // a fresh first page on retry instead of appending to that earlier chain.
  function restart(){refresh(n=>n+1)}
  if (denied) return <Feedback code={failure}/>
  return <div className="release-picker">
    {(missing||unavailable)&&<Notice>当前发布不可用，请从发布历史重新选择。</Notice>}
    {head && head !== release && head!==dismissed && <div className="workspace-line">
      <Notice>新发布 · {head}</Notice>
      <UiButton onClick={()=>dismiss(head)}>保留当前发布</UiButton>
      <UiButton onClick={() => choose(head)}>切换至新发布</UiButton>
    </div>}
    <Disclosure onOpenChange={expanded=>{if(expanded)request(true)}} label={<><History aria-hidden/>发布历史 · {release}</>}>
      {lazy&&requested&&!failure&&<UiButton type="button" disabled={busy} onClick={restart}>
        <RefreshCw aria-hidden/>刷新历史
      </UiButton>}
      <ul className="repository-list">{failure!=='BAD_CURSOR'&&rows.map(([id,item]) =>
        <li key={id} aria-current={id === release ? 'true' : undefined} className="repository-row workspace-line">
          <div style={{minWidth:0,overflowWrap:'anywhere'}}><strong>{id}</strong>
            {'unavailable' in item?<small>提交与配置未核验</small>:item.repository?<>
              <p>{item.repository} · <code>{item.commit}</code>{item.overlay&&' · 含未提交变更'}</p>
              <small>配置 SHA-256 · <code>{item.profile}</code></small>
              <Dependencies items={item.dependencies}/>
            </>:<> · <code>{item.commit}</code>
            {item.dependencies.length>pageSize ? <><small>配置 {item.profile}</small><Dependencies items={item.dependencies}/></> :
              <small>配置 {item.profile} · {item.dependencies.length ? '依赖 ' + item.dependencies.join('、') : '无依赖'}</small>}</>}</div>
          <UiButton aria-label={id === release ? '当前发布 ' + id : undefined}
            disabled={id === release} onClick={() => choose(id)}>{id === release ? '当前' : '切换到 ' + id}
            {id!==release&&<ArrowRight aria-hidden/>}</UiButton>
        </li>)}</ul>
      {!busy&&!failure&&cursor===null&&!rows.length&&<Notice>暂无发布记录</Notice>}
      {busy && <Notice>加载中…</Notice>}
      {failure ? <Feedback code={failure} retry={lazy?restart:()=>void query.more()}/> :
        cursor && <UiButton aria-label="加载更多发布" disabled={busy} onClick={()=>void query.more()}>加载更多</UiButton>}
    </Disclosure>
  </div>
}
