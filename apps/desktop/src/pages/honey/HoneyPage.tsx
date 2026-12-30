import {Button as UiButton} from '../../components/ui/Button'
import {Disclosure} from '../../components/ui/Disclosure'
import { Input } from '../../components/ui/Fields'
import { useCallback, useId, useMemo, useState } from 'react'
import AISources, { SourceToggle, type Source } from '../../components/kokonutui/ai-sources'
import { useRevoked } from './grant'
import type { Context, Inputs, Release } from '../../api/contracts'
import {HoneyLinks} from '../ReadingLinks'
import { Field,Notice } from '../../ui/Controls'
import { BookOpen,Database,Droplet,RefreshCw } from 'lucide-react'
import { Related } from './Records'
import { PositionExcerpt } from './PositionExcerpt'
import { ArchiveExcerpt } from './ArchiveExcerpt'
import type { Detail } from './knowledge'
import { composing } from '../../navigation/keyboard'
import { Feedback } from '../../ui/feedback/Feedback'
import { usePinned } from '../pinned'
import { ReplayPanel, type Binding, type ReplayHost } from './ReplayPanel'
import { nativeReplay } from './nativeReplay'
import { SourceViewer, type Anchor, type Archive } from './SourceViewer'
import {CallExcerpt} from './CallExcerpt'
import {HoneyPulse} from './HoneyPulse'
import type {CallSource} from '../../api/callSource'

type Subject = Inputs['explain']['subject']
type Reason = {label:string;anchor?:Anchor}
export type Explanation = Binding & {
  detail?:Detail
  scope:string; support:Reason[]; against:Reason[]
  tables:string[]; premises:{rule:string;description:string}[]
}
export type HoneyHost = {
  explain:(request:Inputs['explain'],signal:AbortSignal)=>Promise<Explanation>
  summaryOnly?:boolean
  native?:boolean
  remote?:boolean
  reading?:Context
  source?:CallSource
  archive?:Archive; actions?:ReplayHost
}
type Props = {context:Release; host:HoneyHost; subject?:Subject}
function Reasons({group,host,data}:{group:'support'|'against';host:HoneyHost;data:Explanation}) {
  const archive=host.remote?undefined:host.archive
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
  const title=useId()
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
  const actions=useMemo(()=>data&&host.native&&!host.remote?nativeReplay(data):undefined,[data,host])
  if (failure==='BAD_QUERY' && 'honey_id' in subject && (host.summaryOnly||host.native))
    return <Notice tone="error">当前连接无法解析这份蜜，请从来源页重开</Notice>
  if (failure) return <>
    <Feedback code={failure} retry={reload}/>
    {host.native&&!host.remote&&host.source&&failure==='BAD_FRAME'&&<section aria-label="原文权限"><Notice>仅限关系摘要</Notice></section>}
  </>
  if (data===false) return <><Notice tone="error">蜜读取失败</Notice><UiButton onClick={reload}><RefreshCw aria-hidden/>重试</UiButton></>
  if (!data) return <Notice>读取蜜…</Notice>
  const {workspace,release,honey_id,rule_version,member,relation,args} = data
  return <div className="aux">
    <p><HoneyPulse/>发布 {release} · 蜜 {honey_id}</p>
    <h2>{member?'关系成立':'关系不成立'}</h2>
    <p id={title}>{relation+'('+args.join(', ')+')'}</p>
    <p>适用范围 · {data.scope}</p>
    {host.native&&!host.remote&&<ArchiveExcerpt binding={{workspace,release,honey_id,relation,args,member,rule_version}}/>}
    {host.native&&!host.remote&&data.detail&&member&&relation==='R04'&&args.length===2&&/^[a-f0-9]{64}$/.test(honey_id)&&
      <PositionExcerpt key={JSON.stringify([workspace,release,honey_id,args])} context={context}
        service={data.detail.service} subject={{file:args[0],entity:args[1],honey_id}} description={title}/>}
    {!host.remote&&(host.summaryOnly||host.native&&(relation==='R18'||host.source&&relation==='R11'))&&
      <section aria-label="原文权限"><CallExcerpt binding={data} source={host.source}/></section>}
    {host.native&&host.reading&&<HoneyLinks context={host.reading} binding={data}/>}
    {!host.summaryOnly&&<>
    {(!data.detail||data.detail.claim)&&<>
    {data.support.length>0 && data.against.length>0 && <Notice>支持与反证并存</Notice>}
    <div className="aux-split">
      <Reasons data={data} group="support" host={host}/>
      <Reasons data={data} group="against" host={host}/>
    </div>
    </>}
    {data.detail&&<Related context={context} detail={data.detail}/>}
    <h2 className="aux-line"><BookOpen aria-hidden/>规则前提</h2>
    {data.premises.map(({rule,description},i)=><Disclosure className="aux-card" key={i} label={<>{rule}</>}><p className="reader-honey-id">{description}</p></Disclosure>)}
    {host.remote||data.detail&&!actions?<section className="aux-card">
      <h2 className="aux-line"><Database aria-hidden/>规则读取范围</h2>
      <p>{rule_version} · 读取表 {data.tables.join('、')||'无'}</p>
    </section>:<ReplayPanel binding={{workspace,release,honey_id,rule_version,member,relation,args}} tables={data.tables}
      host={actions??{...host.actions,grant:host.actions?.grant??host.archive?.grant}}/>}
    </>}
  </div>
}
const checks={
  R78:['主张冲突','快照','主张'],R43:['陈述适用','快照','主张'],
  R46:['直接证据','快照','主张','状态'],R47:['正向推导','快照','主张'],
  R42:['陈述可见','快照','陈述','主张','极性'],R45:['规则适用','快照','规则','主张'],
  R44:['读取依赖','查询','依赖'],
  R04:['源码位置','文件','位置'],R36:['注释关联','片段','声明'],R38:['已发布条款','片段','声明','条款'],
  R56:['文档引用','快照','片段','目标'],R57:['示例调用','快照','片段','实现'],
  R60:['规范条款','快照','片段','对象','条款'],R61:['文档主张','快照','片段','标签','主张'],
  R62:['设计理由','快照','对象','决策','方案','理由','片段'],
  R64:['主张复核','变更','片段','主张'],
  R80:['理由原句','快照','对象','决策','方案','理由','片段','陈述'],
  R81:['写入路径','运行','发送','写入','对象'],R82:['未证实路径','运行','发送','写入','对象'],
} as const
function Lookup({context,host}:Props){
  const [relation,choose]=useState<keyof typeof checks>('R78')
  const [values,fill]=useState<Record<string,string>>({})
  const [subject,show]=useState<Subject>()
  const fields=checks[relation].slice(1)
  function edit(label:string,value:string){show(undefined);fill({...values,[label]:value})}
  return <div className="aux">
    <form className="workspace-line" onSubmit={event=>{
      event.preventDefault()
      const args=fields.map(label=>values[label]??'')
      if(args.every(x=>/^(0|[1-9]\d*)$/.test(x)))show({relation,args})
    }}>
      <Field label="关系" value={relation} onValueChange={nextValue=>{
        choose(nextValue as keyof typeof checks);show(undefined);fill({})
      }}>
        {Object.entries(checks).map(([id,[label]])=><Field.Option key={id} value={id}>{id} · {label}</Field.Option>)}
      </Field>
      {fields.map(label=>label==='状态'||label==='极性'?
        <Field key={label} label={label} required value={values[label]??''} onValueChange={nextValue=>edit(label,nextValue)}>
          <Field.Option value="">请选择</Field.Option>
          {(label==='状态'?['空缺','支持','反证','冲突']:['反向','正向']).map((name,i)=>
            <Field.Option key={name} value={i}>{name}</Field.Option>)}
        </Field>:
        <label key={label}>{label}<Input className="field" required inputMode="numeric" pattern="0|[1-9][0-9]*"
          value={values[label]??''} onChange={event=>edit(label,event.target.value)}/></label>)}
      <UiButton type="submit"><Droplet aria-hidden/>查看蜜</UiButton>
    </form>
    {subject&&<Reader key={JSON.stringify(subject)} context={context} host={host} subject={subject}/>}
  </div>
}
export function HoneyPage({context,host,subject}:Props) {
  if(!subject&&host.native)return <Lookup key={JSON.stringify([context.workspace,context.release])} context={context} host={host}/>
  if (!subject) return <Notice>选择关系或符号</Notice>
  return <Reader key={JSON.stringify([context,subject])} context={context} host={host} subject={subject}/>
}
