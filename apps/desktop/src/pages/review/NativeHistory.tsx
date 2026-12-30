import {Button as UiButton} from '../../components/ui/Button'
import {Disclosure} from '../../components/ui/Disclosure'
import {useState} from 'react'
import {BookOpen,History,ListFilter} from 'lucide-react'
import type {ReviewEvent} from '../../api/publication'
import {DiffPages} from '../../components/kokonutui/ai-diff-review'
import {Notice} from '../../ui/Controls'

const votes={proposal:'提议',published:'已发布',rejected:'已否决'}
function order(left:ReviewEvent,right:ReviewEvent){
  const a=left.revision,b=right.revision
  return a.length-b.length||(a===b?0:a<b?-1:1)
}

function Event({record,release}:{record:ReviewEvent;release:string}){
  const [snap,obj,decision,choice,reason,fragment,evidence]=record.args
  const {citation,polarity}=record
  return <li className="aux-card">
    <strong>修订 {record.revision} · 快照 {snap} · {votes[record.vote]}</strong>
    <p>对象 {obj} · 决定 {decision} · 方案 {choice}</p>
    {record.replacements.map(([newer,older],i)=>
      <p key={i}>文档替代 · {older} → {newer} · R63</p>)}
    {record.changes.length>0&&<p>片段变更 · {record.changes.join('、')} · R64</p>}
    {record.conflict&&<Notice>决定存在相反证据 · R46</Notice>}
    {record.mappings.length>0&&<Notice>概念映射冲突 · {record.mappings.join('、')} · R73</Notice>}
    <dl>
      <dt>原理由</dt>
      <dd>{reason} · {record.valid?'理由有据 · R62':polarity===3?'支持与反对并存':'未核定'}</dd>
      {record.alternatives.length>0&&<>
        <dt>未采纳方案 · R67</dt>
        <dd>{record.alternatives.map(([other,why],i)=>
          <p key={i}>方案 {other} · 反对理由 {why}</p>)}</dd>
      </>}
      {(polarity===2||polarity===3)&&<>
        <dt>反证 · R79</dt><dd>{polarity===3?'理由存在争议':'仅有反对记录'} · 理由 {reason}
          {record.counters.length>0&&' · 蜜 '+record.counters.join('、')}</dd>
      </>}
    </dl>
    {record.reconsider&&<Notice>待复议 · 假设失效 {record.assumptions.join('、')} · R74</Notice>}
    {citation?<Disclosure label={<><BookOpen size={15} aria-hidden="true"/> 查看引文 · 片段 {fragment}</>}>
      <p>发布 {release} · 文档 {citation.doc} · 字节 [{citation.start}, {citation.end})</p>
      <blockquote><DiffPages label="原版引文" type="before" text={citation.text}/></blockquote>
      <p>蜜 {evidence} · R80({record.args.join(', ')})</p>
      <DiffPages label="引文摘要" type="context" text={'SHA-256 · '+citation.digest}/>
    </Disclosure>:<p>片段 {fragment} · {record.valid?'引文原文不可用':'未核验为有效引文'}</p>}
  </li>
}

export function NativeHistory({records,release}:{records:ReviewEvent[];release:string}){
  const [pending,filter]=useState(false)
  const count=records.filter(entry=>entry.reconsider).length
  const ordered=records.filter(entry=>!count||!pending||entry.reconsider).sort(order)
  if(!records.length)return null
  return <Disclosure label={<><History size={16} aria-hidden="true"/> 决定历史 · {records.length} 条
      {count>0&&' · 待复议 '+count+' 条'}</>}>
    {count>0&&<UiButton type="button" aria-pressed={pending} onClick={()=>filter(!pending)}>
      <ListFilter size={16} aria-hidden="true"/>{pending?'查看全部记录':'只看待复议'}
    </UiButton>}
    <ol>{ordered.map((record,i)=><Event key={JSON.stringify([record.args,record.citation?.digest,i])}
      record={record} release={release}/>)}</ol>
  </Disclosure>
}
