import { useCallback, useId, useState } from 'react'
import AISources, { SourceToggle, type Source } from '../../components/kokonutui/ai-sources'
import { useRevoked } from './grant'
import type { Inputs, Release } from '../../api/contracts'
import { Notice } from '../../ui/Controls'
import { composing } from '../../navigation/keyboard'
import { Feedback } from '../../ui/feedback/Feedback'
import { usePinned } from '../pinned'
import { ReplayPanel, type Binding, type ReplayHost } from './ReplayPanel'
import { SourceViewer, type Anchor, type Archive } from './SourceViewer'
import {CallExcerpt} from './CallExcerpt'
import {HoneyPulse} from './HoneyPulse'
import type {CallSource} from '../../api/callSource'

type Subject = Inputs['explain']['subject']
type Reason = {label:string;anchor?:Anchor}
export type Explanation = Binding & {
  scope:string; support:Reason[]; against:Reason[]
  tables:string[]; premises:{rule:string;description:string}[]
}
export type HoneyHost = {
  explain:(request:Inputs['explain'],signal:AbortSignal)=>Promise<Explanation>
  summaryOnly?:boolean
  source?:CallSource
  archive?:Archive; actions?:ReplayHost
}
type Props = {context:Release; host:HoneyHost; subject?:Subject}
function Reasons({group,host,data}:{group:'support'|'against';host:HoneyHost;data:Explanation}) {
  const {archive}=host
  const revoked=useRevoked(archive?.grant)
  const prefix=useId()
  const [opened,setOpened]=useState<{id:string;archive:Archive;grant:AbortSignal}>()
  const sources=data[group].map(({label,anchor},i):Source=>{
    const id=JSON.stringify([data.workspace,data.release,data.honey_id,group,i,anchor])
    const panel=prefix+'-'+i
    const row={id,title:label}
    if(!archive||revoked||!anchor)return {...row,kind:'record'}
    const visible=opened?.id===id&&opened.archive===archive&&opened.grant===archive.grant
    return {...row,kind:anchor.kind,content:<div onKeyDown={event=>{
      if(!visible||event.key!=='Escape'||composing(event.nativeEvent)||event.defaultPrevented||
        event.ctrlKey||event.altKey||event.metaKey)return
      event.preventDefault()
      event.currentTarget.querySelector<HTMLButtonElement>('button[aria-expanded]')?.focus()
      setOpened(undefined)
    }}>
      <SourceToggle aria-expanded={visible} aria-controls={visible?panel:undefined}
        onClick={()=>setOpened(visible?undefined:{id,archive,grant:archive.grant})}/>
      {visible && <div id={panel}><SourceViewer context={{workspace:data.workspace,release:data.release}}
        honey_id={data.honey_id} archive={archive} anchor={anchor}/></div>}
    </div>}
  })
  return <AISources label={group==='support'?'支持':'反证'} sources={sources} onCollapse={()=>setOpened(undefined)}/>
}
function Reader({context,host,subject}:{context:Release;host:HoneyHost;subject:Subject}) {
  const identity = JSON.stringify(subject)
  const read = useCallback(async (scope:Release,signal:AbortSignal)=>{
    const reply = await host.explain({...scope,view:'summary',subject},signal)
    if (typeof reply.honey_id!=='string' || !reply.honey_id.trim() || reply.rule_version!=='triai/1' || typeof reply.member!=='boolean' ||
      typeof reply.relation!=='string' || !reply.relation.trim() || !Array.isArray(reply.args) ||
      !reply.args.every(v=>typeof v==='string' && /^(0|[1-9][0-9]*)$/.test(v)) ||
      !Array.isArray(reply.tables) || !reply.tables.every(v=>typeof v==='string' && v.trim()) ||
      ('honey_id' in subject ? reply.honey_id!==subject.honey_id :
        reply.relation!==subject.relation || JSON.stringify(subject.args)!==JSON.stringify(reply.args))) throw Error()
    return reply
  },[host,identity])
  const {data,reload,failure} = usePinned(context,read)
  if (failure==='BAD_QUERY' && host.summaryOnly) return <Notice tone="error">当前连接无法解析这份蜜，请从来源页重开</Notice>
  if (failure) return <Feedback code={failure} retry={reload}/>
  if (data===false) return <><Notice tone="error">蜜读取失败</Notice><button onClick={reload}>重试</button></>
  if (!data) return <Notice>读取蜜…</Notice>
  const {workspace,release,honey_id,rule_version,member,relation,args} = data
  return <div className="aux">
    <p><HoneyPulse/>发布 {release} · 蜜 {honey_id}</p>
    <h2>{member?'关系成立':'关系不成立'}</h2>
    <p>{relation+'('+args.join(', ')+')'}</p>
    <p>适用范围 · {data.scope}</p>
    {host.summaryOnly ? <CallExcerpt binding={data} source={host.source}/> : <>
    {data.support.length>0 && data.against.length>0 && <Notice>支持与反证并存</Notice>}
    <div className="aux-split">
      <Reasons data={data} group="support" host={host}/>
      <Reasons data={data} group="against" host={host}/>
    </div>
    <h2>规则前提</h2>
    {data.premises.map(({rule,description},i)=><details key={i}><summary>{rule}</summary>{description}</details>)}
    <ReplayPanel binding={{workspace,release,honey_id,rule_version,member,relation,args}} tables={data.tables}
      host={{...host.actions,grant:host.actions?.grant??host.archive?.grant}}/>
    </>}
  </div>
}
export function HoneyPage({context,host,subject}:Props) {
  if (!subject) return <Notice>选择关系或符号</Notice>
  return <Reader key={JSON.stringify([context,subject])} context={context} host={host} subject={subject}/>
}
