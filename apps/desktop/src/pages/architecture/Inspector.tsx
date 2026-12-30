import {useState,type ReactNode} from 'react'
import {Button} from '@/preview/ui/button'
import {CornerDownRight,EyeOff,Focus,Layers,Plus,X} from 'lucide-react'
import {label,status,type Fact,type Index,type Snapshot,type Vertex} from './model'
import type {Bundle} from './layout'
import type {Pick} from './Diagram'
const reasons:Record<string,string>={
  'cache-and-search-prefix-not-observed':'尚不清楚实际使用了哪个缓存或搜索路径',
  'module-resolution-and-version':'未确定实际解析到的模块版本',
  'calling-convention-layout-or-symbol-visibility':'还需核对调用约定、内存布局和符号可见性',
  'process-and-effective-value':'还需核对进程与实际生效值',
  'command-resolution-and-argument-domain':'未确认实际命令和参数范围',
  'schema-version-and-route':'缺少格式版本或实际路由的依据',
  'predicate-and-operands-unverified':'规则条件和作用对象尚未核实',
  'missing-selection-and-applicability':'缺少选用依据和适用范围',
  'guards-disjoint':'双方适用条件互斥',
  'guidance-does-not-prove-resolved-input':'文档中提到了这一步，尚未观察实际输入',
  'module-version-and-export-visibility':'模块版本和导出可见性尚未核实',
}
const names:Record<string,string>={resource:'依赖项',consumer_target:'使用目标',label:'提供方标签',generation:'生成',consumption:'使用',compatibility:'兼容性',adapter:'提取器',supports:'支持记录',input:'输入',output:'输出',entry:'入口',resource_key:'所需资源',offer_key:'提供资源',resource_kind:'资源类型',rule:'规则版本',role:'角色',description:'职责',priority:'优先级',category:'类别',scope:'适用范围',loading:'加载',selection:'选择',runtime:'运行',matches:'匹配数',configuration:'配置',action:'操作',outcome:'结果',exceptions:'例外',condition:'条件',command:'命令',truncated:'截断'}
function More<T>({items,show}:{items:T[];show:(item:T,i:number)=>ReactNode}){
  const [end,more]=useState(12)
  return <>{items.slice(0,end).map(show)}
    {items.length>end&&<Button variant="outline" onClick={()=>more(end+24)}>加载更多 · 剩余 {items.length-end} 项</Button>}
  </>
}
function RecordView({fact,first,id}:{fact:Fact;first:boolean;id:number}){
  const source=fact.evidence[0]
  return <details className="ar-record" open={first}>
    <summary>{label(fact.kind)} · {status(fact.status)} · {fact.attrs.resource_key||fact.attrs.resource||fact.object||fact.subject}
      {source&&<small>{source.file.path.split('/').pop()} · {source.line?'L'+source.line:'字节 '+source.start}</small>}</summary>
    <div className="ar-meta">{fact.stage} · #{id} · {fact.repo}{fact.target_repo?' → '+fact.target_repo:''}</div>
    {fact.attrs.consumer_target&&fact.attrs.label&&<p>{fact.attrs.consumer_target} → {fact.attrs.label}<br/>仅核验静态依赖声明，尚未观察实际构建选择与链接。</p>}
    {fact.subject&&<details><summary>记录标识</summary><p>{fact.subject}{fact.object&&<> → {fact.object}</>}</p></details>}
    {fact.condition&&<p>适用条件　{fact.condition}</p>}
    {fact.gap&&<p className="ar-gap">{fact.status==='excluded'?'排除原因':fact.status==='conflict'?'冲突依据':'待核对'}　<span title={fact.gap}>{Object.hasOwn(reasons,fact.gap)?reasons[fact.gap]:fact.gap}</span></p>}
    {fact.attrs.description&&<p>{fact.attrs.description}</p>}
    {!!Object.keys(fact.attrs).length&&<details><summary>推导与适用范围</summary><dl>
      {Object.entries(fact.attrs).map(([k,v])=><div key={k}><dt>{Object.hasOwn(names,k)?names[k]:k}</dt><dd>{v||'—'}</dd></div>)}
    </dl></details>}
    {fact.evidence.length===0&&<p>此记录没有原文跨度</p>}
    <More items={fact.evidence} show={(e,i)=><details key={i} open={first&&i<2}>
      <summary><bdi>{e.file.repo} / {e.file.path} · {e.line?'L'+e.line:'字节 '+e.start}</bdi></summary>
      <code>{e.file.commit}</code>
      <div className="ar-meta">{e.file.config||'未限定配置'} · 字节 [{e.start}, {e.end})</div>
      <pre>{e.text}</pre>
    </details>}/>
  </details>
}
function EdgeDetails({s,bundle}:{s:Snapshot;bundle:Bundle}){
  const support=new Set(bundle.supports)
  const pairs=new Set(bundle.supports.map(i=>{
    const f=s.facts[i]
    return JSON.stringify([f.repo,f.target_repo,f.kind,f.subject,f.object,f.condition,f.attrs.resource_key])
  }))
  // Compare only the same directed claim, scope and configuration, never
  // counter-evidence from a similarly named resource in a different target.
  const opposing:number[]=[]
  s.facts.forEach((f,i)=>{
    if(!support.has(i)&&['conflict','excluded'].includes(f.status)&&
       pairs.has(JSON.stringify([f.repo,f.target_repo,f.kind,f.subject,f.object,f.condition,f.attrs.resource_key])))opposing.push(i)
  })
  return <>
    <p>{status(bundle.state)} · {bundle.relations.length} 组关系 · {bundle.supports.length} 条支持记录</p>
    {opposing.length>0&&<details><summary>同条件下的冲突或排除记录 · {opposing.length}</summary>
      <More items={opposing} show={(id,j)=><RecordView key={id} id={s.indices?.[id]??id} fact={s.facts[id]} first={!j}/>}/>
    </details>}
    <More items={bundle.relations} show={(e,i)=><section key={i}>
      <h4>{label(e.kind)} · {e.supports.length} 项</h4>
      <p>适用条件　{e.condition||'未注明'}</p>
      {!!e.hidden&&<p>此快照另有 {e.hidden} 项未随文件导出，请打开完整架构快照。</p>}
      <More items={e.supports} show={(id,j)=><RecordView key={id} id={s.indices?.[id]??id} fact={s.facts[id]} first={!i&&!j}/>}/>
    </section>}/>
  </>
}
const categories=['role','capability','component','member','deviation','contract']
function NodeDetails({node,index}:{node:Vertex;index:Index}){
  const {s}=index
  const byKind=new Map<string,number[]>()
  for(const i of node.facts){
    const f=s.facts[i]
    let group=byKind.get(f.kind)
    if(!group)byKind.set(f.kind,group=[])
    group.push(i)
  }
  const order=(k:string)=>categories.includes(k)?categories.indexOf(k):categories.length
  return <>
    {node.members.map(repo=>{
      const p=s.repositories.find(x=>x.repo===repo)
      return <details key={repo}><summary>{repo} · {p?.commit.slice(0,10)||'未绑定'}</summary><code>{p?.commit}</code><p>{p?.config}</p>
        {s.counts&&Object.hasOwn(s.counts,repo)&&<dl>{Object.entries(s.counts[repo]).map(([kind,n])=><div key={kind}><dt>{label(kind)}</dt><dd>{n}</dd></div>)}</dl>}</details>
    })}
    <p>{node.facts.length} 项来源记录，按类型查看各自的核验状态</p>
    {[...byKind].sort(([a],[b])=>order(a)-order(b)).map(([kind,items],i)=><details key={kind} open={i===0}>
      <summary>{label(kind)} · {items.length}</summary>
      <More items={items} show={(id,j)=><RecordView key={id} id={s.indices?.[id]??id} fact={s.facts[id]} first={!i&&!j}/>}/>
    </details>)}
  </>
}
export function Inspector({pick,index,nodes,close,hide,expand,focus,components}:{
  pick:Pick;index:Index;nodes:Vertex[];close:()=>void;hide:(name:string)=>void;expand:(id:string)=>void;focus:(id:string)=>void;components:(repo:string)=>void
}){
  const title=(id:string)=>nodes.find(n=>n.id===id)?.title
  const node='node' in pick?pick.node:null
  return <aside className="ar-inspector" aria-label="来源与证据">
    <div className="ar-row"><h3>{'node' in pick?pick.node.title:title(pick.bundle.source)+' → '+title(pick.bundle.target)}</h3>
      <Button aria-label="关闭详情" variant="ghost" onClick={close}><X/></Button>
    </div>
    {node&&<div className="ar-row">
      {node.group&&<Button variant="outline" onClick={()=>expand(node.group!)}><Plus/>展开分组</Button>}
      <Button variant="outline" onClick={()=>focus(node.id)}><Focus/>聚焦相邻关系</Button>
      {node.members.length===1&&<>
        {node.family==='repository'&&<Button variant="outline" onClick={()=>components(node.members[0])}><Layers/>内部组件</Button>}
        <Button variant="ghost" onClick={()=>hide(node.members[0])}><EyeOff/>隐藏仓库</Button>
      </>}
    </div>}
    {'node' in pick?<NodeDetails node={pick.node} index={index}/>:<>
      <div className="ar-meta"><CornerDownRight size={13}/> 按配置与关系类型分别列出，来源顺序不表示实际执行时序。</div>
      <EdgeDetails s={index.s} bundle={pick.bundle}/>
    </>}
  </aside>
}
