import { navigate } from '../../navigation/routes'
import type { Release } from '../../api/contracts'

const labels = {candidate:'候选',confirmed:'人工确认',rejected:'已否决',unmatched:'未匹配'}
export type Continuity = {
  kind:keyof typeof labels; from:string; to?:string
  parameters:readonly string[]
  decision?:{honey:string;release:string}
}

export function ContinuityDetail({context,records}:{context:Release;records:readonly Continuity[]}) {
  return <details>
    <summary>延续依据 · {records.length}</summary>
    {records.map((record,index)=><div className="workspace-line" key={index}>
      <strong>{labels[record.kind]}</strong>
      <span>{record.from} → {record.to ?? '无对应声明'}</span>
      <small>{record.parameters.join(' · ')}</small>
      {record.decision && <button onClick={() => {
        const {release,honey} = record.decision!
        navigate({page:'honey',context:{workspace:context.workspace,release},selection:honey})
      }}>原裁定</button>}
    </div>)}
  </details>
}
