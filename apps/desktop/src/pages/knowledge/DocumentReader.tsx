import {Button as UiButton} from '../../components/ui/Button'
import type { Release } from '../../api/contracts'
import { navigate } from '../../navigation/routes'
import { Notice } from '../../ui/Controls'

const relations = { mention:'提及', example:'示例', contract:'约束', concept:'概念映射', claim:'主张', reason:'决策理由' }
const scopeLabels = { applies:'适用', outside:'不适用', unknown:'适用范围未知' }
const decisions = { candidate:'候选', confirmed:'已确认', rejected:'已否决' }
export type DocumentFragment = {
  document:string
  revision:string
  section:string
  anchor:string
  fragment:string
  bytes:readonly [string,string]
  text:string
  applicability:keyof typeof scopeLabels
  recheck:boolean
  supersedes?:string
  supersededBy?:string
  relations:readonly {kind:keyof typeof relations; label:string; decision:keyof typeof decisions}[]
  reviewItem?:string
}

export function DocumentReader({context,fragments}: {context:Release; fragments:readonly DocumentFragment[]}) {
  return <div className="workspace-content">
    <h2>关联文档</h2>
    {!fragments.length && <Notice>无关联片段</Notice>}
    {fragments.map(item => <article key={JSON.stringify([item.document,item.revision,item.fragment])}
      className="repository-row document-fragment">
      <div className="workspace-line">
        <strong>{item.document} · {item.revision}</strong>
        <span>{scopeLabels[item.applicability]}</span>
      </div>
      <small>{item.section} · #{item.anchor} · 字节 [{item.bytes[0]}, {item.bytes[1]})</small>
      <blockquote>{item.text}</blockquote>
      {item.recheck && <Notice>待复核</Notice>}
      <dl>{item.relations.map((link,i) => <div key={i} className="document-relation">
        <dt>{relations[link.kind]}</dt>
        <dd>{link.label} · {decisions[link.decision]}</dd>
      </div>)}</dl>
      {item.supersedes && <p>取代 {item.supersedes}</p>}
      {item.supersededBy && <p>已被 {item.supersededBy} 取代</p>}
      {item.reviewItem && <UiButton onClick={() =>
        navigate({page:'review',context,selection:item.reviewItem})}>复核片段</UiButton>}
    </article>)}
  </div>
}
