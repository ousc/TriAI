import {useRef,useState,type ReactNode} from 'react'
import type { Release } from '../../api/contracts'
import { navigate } from '../../navigation/routes'
import {Notice} from '../../ui/Controls'
import {Evidence,More,type Scope,useRows} from './Relations'

type Source = {release:string; honey:string; label:string}

type Comparison=Scope&{pair:string[];usage:string}

// Closing a disclosure unmounts its readers and cancels their exact cursors.
function Disclosure({label,children}:{label:string;children:ReactNode}){
  const [open,setOpen]=useState(false)
  return <details onToggle={event=>setOpen(event.currentTarget.open)}>
    <summary>{label}</summary>
    {open&&children}
  </details>
}

function Clauses({snapshot,subject,title,...props}:Scope&{snapshot:string;subject:string;title:string}){
  // R60 is snapshot-specific. R37 alone also returns clauses that may not
  // apply at that snapshot.
  const clauses=useRows(props,'R60',[snapshot,null,subject,null])
  return <>
    <strong>{title} · 声明 {subject}</strong>
    {clauses.rows.map(args=><div className="workspace-line" key={JSON.stringify(args)}>
      <span>片段 {args[1]}</span>
      <Evidence {...props} relation="R60" args={args} label={title+' '+args[3]+' · 查看蜜'}/>
    </div>)}
    {clauses.cursor===null&&!clauses.rows.length&&<Notice>未查到适用条款</Notice>}
    <More label={title} page={clauses}/>
  </>
}

function Contracts({pair,usage,before,after,...props}:Comparison&{before:string;after:string}){
  const [change,old,next]=pair
  const original=useRef<HTMLTableCellElement>(null)
  const compatible=useRows(props,'R41',[before,after])
  const affected=useRows(props,'R71',[change,before,after,usage])
  const examples=useRows(props,'R72',[before,after,null])
  const inconsistent=compatible.rows.length>0&&(affected.rows.length>0||examples.rows.length>0)
  return <>
    <div className="workspace-table"><table>
      <caption>使用点 {usage} · 契约对照</caption>
      <thead><tr><th scope="col">基线 {old}</th><th scope="col">目标 {next}</th></tr></thead>
      <tbody><tr>
        <td tabIndex={-1} ref={original}><Clauses {...props} title="原条款" snapshot={old} subject={before}/></td>
        <td><Clauses {...props} title="新条款" snapshot={next} subject={after}/></td>
      </tr></tbody>
    </table></div>
    {inconsistent?<Notice tone="error">兼容性记录冲突，请复核。</Notice>:<>
      {compatible.rows[0]&&<div className="workspace-line">已核对输入域内兼容
        <Evidence {...props} relation="R41" args={compatible.rows[0]}/></div>}
      {affected.rows[0]&&<div className="workspace-line">原使用点 {usage} 存在契约风险
        <Evidence {...props} relation="R71" args={affected.rows[0]}/></div>}
      {!compatible.rows.length&&!affected.rows.length&&compatible.cursor===null&&affected.cursor===null&&
        <Notice>兼容性未确定</Notice>}
    </>}
    <More label="兼容性" page={compatible}/><More label="受影响调用" page={affected}/>
    {examples.rows.map(args=><div className="workspace-line" key={args[2]}>
      <span>反例输入编号 <code>{args[2]}</code></span>
      <Evidence {...props} relation="R72" args={args} label="反例依据"/>
      <button onClick={()=>original.current?.focus()}>核对原条款</button>
    </div>)}
    {examples.cursor===null&&!examples.rows.length&&<Notice>未登记反例输入</Notice>}
    <More label="反例输入" page={examples}/>
  </>
}

function Alternatives({before,...props}:Comparison&{before:string}){
  const {pair:[change],usage,scope,service}=props
  const io={scope,service}
  const mappings=useRows(io,'R49',[change,before,null,null])
  const advice=useRows(io,'R83',[change,usage,null])
  const conflicts=useRows(io,'R84',[change,usage])
  const missing=useRows(io,'R85',[change,usage])
  const ready=[mappings,advice,conflicts,missing].every(q=>q.cursor===null&&!q.failure)
  const targets=new Map<string,string[][]>()
  for(const row of mappings.rows){
    const rows=targets.get(row[2])??[]
    rows.push(row)
    targets.set(row[2],rows)
  }
  return <>
    {conflicts.rows[0]&&<div className="workspace-line">迁移意见冲突
      <Evidence {...io} relation="R84" args={conflicts.rows[0]}/></div>}
    {missing.rows[0]&&<div className="workspace-line">拆分后缺少正向意见
      <Evidence {...io} relation="R85" args={missing.rows[0]}/></div>}
    {targets.size>0&&<div className="workspace-table"><table>
      <caption>声明 {before} · 使用点 {usage}</caption>
      <thead><tr><th scope="col">目标</th><th scope="col">映射依据</th><th scope="col">迁移意见</th></tr></thead>
      <tbody>{[...targets].map(([target,rows])=>{
        const positive=rows.some(row=>row[3]==='1')
        const negative=rows.some(row=>row[3]==='0')
        const opinion=advice.rows.find(row=>row[2]===target)
        const status=!ready?'核对未完成':positive&&negative?'映射冲突':!positive?'映射未确认':
          conflicts.rows.length?'使用点意见冲突':missing.rows.length?'缺少正向意见':
          advice.rows.length>1?'意见待复核':opinion?'有迁移建议':'暂无确认建议'
        return <tr key={target}>
          <th scope="row">{target}</th>
          <td>{rows.map(row=><div key={row[3]}><Evidence {...io} relation="R49" args={row}
            label={row[3]==='1'?'支持映射':row[3]==='0'?'反对映射':'核对映射'}/></div>)}</td>
          <td>{status}{opinion&&<Evidence {...io} relation="R83" args={opinion} label="逐点依据"/>}</td>
        </tr>
      })}</tbody>
    </table></div>}
    {!targets.size&&mappings.cursor===null&&<Notice>暂无声明映射</Notice>}
    <More label="映射" page={mappings}/><More label="逐点建议" page={advice}/>
    <More label="冲突" page={conflicts}/><More label="缺失记录" page={missing}/>
    {[...targets].map(([target,rows])=>rows.some(row=>row[3]==='1')&&
      <Disclosure key={target} label={'契约对照 · '+before+' → '+target}>
        <Contracts {...props} before={before} after={target}/>
      </Disclosure>)}
  </>
}

function Binding(props:Comparison){
  const bound=useRows(props,'R11',[props.pair[1],null,props.usage])
  return <>
    {bound.rows.map(row=><div key={row[1]}>
      <div className="workspace-line">原声明 {row[1]}
        <Evidence service={props.service} scope={props.scope} relation="R11" args={row} label="使用点依据"/>
      </div>
      <Alternatives {...props} before={row[1]}/>
    </div>)}
    {bound.cursor===null&&!bound.rows.length&&<Notice>未取得原声明</Notice>}
    <More label="原声明" page={bound}/>
  </>
}

export function PublishedMigration(props:Comparison){
  return <Disclosure label="契约与迁移"><Binding {...props}/></Disclosure>
}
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
