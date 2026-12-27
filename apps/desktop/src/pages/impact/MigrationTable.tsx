import type { Release } from '../../api/contracts'
import { navigate } from '../../navigation/routes'

type Source = {release:string; honey:string; label:string}
export type Migration = {
  before:Source; after:Source
  counterexample?:string
  alternatives:readonly {
    target:string
    status:'available'|'conflict'|'missing'
    opinions:readonly Source[]
  }[]
}

export function MigrationTable({context,migration}: {context:Release; migration:Migration}) {
  function link(source:Source) {
    return <button onClick={() => navigate({page:'honey',context:{...context,release:source.release},selection:source.honey})}>
      {source.label} · {source.release}
    </button>
  }
  return <div>
    <h3>契约与迁移</h3>
    <div className="workspace-line">原条款 {link(migration.before)}</div>
    <div className="workspace-line">新条款 {link(migration.after)}</div>
    {migration.counterexample !== undefined &&
      <p>反例 <code>{migration.counterexample}</code>{link({...migration.before,label:'原条款'})}</p>}
    <div className="workspace-table"><table>
      <thead><tr><th>拆分目标</th><th>状态</th><th>迁移意见</th></tr></thead>
      <tbody>{migration.alternatives.map(item => <tr key={item.target}>
        <th scope="row">{item.target}</th>
        <td>{{available:'已有意见',conflict:'意见冲突',missing:'缺少意见'}[item.status]}</td>
        <td>{item.opinions.map(opinion => <div key={JSON.stringify(opinion)}>{link(opinion)}</div>)}</td>
      </tr>)}</tbody>
    </table></div>
  </div>
}
