// Presentation projection over the Rust release. Never bind endpoints by display name.
type Pin={repo:string;commit:string;config:string}
type Evidence={file:Pin & {path:string};start:number;end:number;line:number;text:string}
export type Fact={stage:string;kind:string;repo:string;target_repo:string;subject:string;object:string;status:string;condition:string;gap:string;attrs:Record<string,string>;evidence:Evidence[]}
type Edge={total?:number;hidden?:number;source:string;target:string;kind:string;status:string;condition:string;supports:number[]}
export type Snapshot={indices?:number[];total_facts?:number;counts?:Record<string,Record<string,number>>;release:string;repositories:Pin[];facts:Fact[];edges:Edge[];levels:Record<string,number>;scc:string[][];open:string[]}
export const views={
  overview:'系统架构总览',dependencies:'仓库间关系',components:'仓库内部组件',capabilities:'能力地图',
  products:'构建与产品组成',specification:'规范与实现追踪',runtime:'运行及数据依赖',impact:'变更影响',
}
export type View=keyof typeof views
export const states:Record<string,string>={candidate:'待核验',unknown:'未决',declared:'声明',verified:'已核验',conflict:'冲突',excluded:'已排除'}
const labels:Record<string,string>={
  'gn-external':'GN 外部依赖','gn-target':'GN 目标',alias:'别名',generate:'生成',link:'声明链接',order:'构建顺序',
  'missing-input':'缺少输入','object-input':'对象输入','member-expression':'成员表达式',subdirectory:'子目录','target-action':'目标动作',
  abi:'二进制接口',file:'文件',directory:'目录',format:'数据格式',tool:'工具',parameter:'命令参数',environment:'环境变量',config:'配置',requirement:'规范要求',
  role_limit:'职责边界',fragment:'片段',instruction:'操作步骤',residual:'待解释观察',product_action:'构建步骤',product_gap:'交付缺口',product_member:'产品成员',open_port:'开放端点',unassigned:'未归属',obligation:'义务',
  component:'组件',member:'成员',shared:'共享成员',role:'职责',contract:'契约',capability:'能力',offer:'提供',demand:'需求',product:'产品',
  dependency:'依赖',build:'构建',call:'调用',runtime:'运行',data:'数据',protocol:'协议',specification:'规范',
  document:'文档',implementation:'实现',delivery:'交付',impact:'影响',deviation:'偏差',package:'包',namespace:'命名空间',
  library:'库',executable:'可执行文件',module:'模块',project:'工程',custom:'自定义目标',install:'安装',test:'测试',
}
export const label=(key:string)=>Object.hasOwn(labels,key)?labels[key]:key
export const status=(key:string)=>Object.hasOwn(states,key)?states[key]:'未决'
const cmp=(a:string,b:string)=>a<b?-1:a>b?1:0
function fields(o:unknown,...keys:string[]){
  return !!o&&typeof o==='object'&&keys.every(key=>typeof (o as Record<string,unknown>)[key]==='string')
}
export function readSnapshot(raw:unknown):Snapshot {
  const s=raw as Snapshot
  if(!s||!fields(s,'release')||!s.release||!Array.isArray(s.repositories)||!Array.isArray(s.facts)||!Array.isArray(s.edges)||
    !s.levels||typeof s.levels!=='object'||Object.values(s.levels).some(v=>!Number.isSafeInteger(v)||v<0))
    throw Error('请选择 TriAI 生成的架构 JSON')
  if(s.total_facts!=null&&(!Number.isSafeInteger(s.total_facts)||s.total_facts<s.facts.length)||
    s.counts!=null&&Object.values(s.counts).some(row=>!row||Object.values(row).some(v=>!Number.isSafeInteger(v)||v<0)))throw Error('快照计数无效')
  if(s.indices!=null&&(!Array.isArray(s.indices)||s.indices.length!==s.facts.length||
    s.indices.some((v,i)=>!Number.isSafeInteger(v)||v<0||v>=(s.total_facts??s.facts.length)||i>0&&v<=s.indices![i-1])))
    throw Error('架构快照缺少有效的原始记录编号')
  const pins=new Map<string,Pin>()
  for(const p of s.repositories){
    if(!fields(p,'repo','commit','config')||!p.repo||pins.has(p.repo))throw Error('仓库版本信息不完整或重复')
    pins.set(p.repo,p)
  }
  for(const f of s.facts){
    if(!fields(f,'stage','kind','repo','target_repo','subject','object','status','condition','gap')||
      !f.attrs||Object.values(f.attrs).some(v=>typeof v!=='string')||!Array.isArray(f.evidence))throw Error('架构事实缺少字段')
    for(const e of f.evidence){
      if(!fields(e,'text')||!fields(e.file,'repo','path','config','commit')||!Number.isSafeInteger(e.line)||e.line<0||
        !Number.isSafeInteger(e.start)||e.start<0||!Number.isSafeInteger(e.end)||e.end<=e.start||
        pins.get(e.file.repo)?.commit!==e.file.commit||pins.get(e.file.repo)?.config!==e.file.config)throw Error('证据位置或版本与架构快照不一致')
    }
  }
  for(const e of s.edges){
    if(!fields(e,'source','target','status','kind','condition')||!Array.isArray(e.supports)||e.hidden!=null&&(!Number.isSafeInteger(e.hidden)||e.hidden<0)||
      e.supports.some(i=>!Number.isSafeInteger(i)||i<0||i>=s.facts.length)||
      e.total!=null&&(!Number.isSafeInteger(e.total)||e.total!==e.supports.length+(e.hidden??0))||
      !e.supports.length||e.supports.some(i=>{
        const f=s.facts[i]
        return f.repo!==e.source||f.target_repo!==e.target||f.condition!==e.condition||
          (f.attrs.resource_kind??f.kind)!==e.kind||!f.evidence.length||e.status!=='unknown'&&f.status!==e.status||
          (e.status==='verified'&&(f.status!=='verified'||f.gap!==''||![e.source,e.target].every(r=>f.evidence.some(x=>x.file.repo===r))))
      }))
      throw Error('架构关系引用了缺失的支持证据')
  }
  if(s.scc!=null&&(!Array.isArray(s.scc)||s.scc.some(g=>!Array.isArray(g)||g.some(r=>!pins.has(r))))||
     s.open!=null&&(!Array.isArray(s.open)||s.open.some(r=>typeof r!=='string')))throw Error('仓库分组无效')
  return {...s,scc:s.scc??[],open:s.open??[]}
}
export type Family='repository'|'assembly'|'component'|'document'|'procedure'|'ability'|'environment'|'product'|'observation'|'external'
export type Vertex={id:string;title:string;family:Family;members:string[];note:string;facts:number[];layer:number;group?:string}
export type Arc=Edge & {id:string;internal?:boolean}
export type Graph={nodes:Vertex[];edges:Arc[];hidden:number;roots:string[];weak:number}
export type Filters={view:View;repo:string;condition:string;kind:string;weak:boolean;hidden:Set<string>;expanded:Set<string>;focus:string}
export function initial(view:View='overview'):Filters{return {view,repo:'',condition:'',kind:'',weak:false,hidden:new Set(),expanded:new Set(),focus:''}}
export function indexSnapshot(s:Snapshot) {
  const byRepo=new Map<string,number[]>(),roles=new Map<string,number[]>(),components=new Map<string,number[]>()
  const add=(groups:Map<string,number[]>,repo:string,index:number)=>{
    const ids=groups.get(repo)
    if(ids)ids.push(index)
    else groups.set(repo,[index])
  }
  s.facts.forEach((f,i)=>{
    add(byRepo,f.repo,i)
    if(f.kind==='role')add(roles,f.repo,i)
    if(f.kind==='component')add(components,f.repo,i)
  })
  // Mirror graph::layout's single ordering partition. A relation from another
  // platform must not remove a source from the root set, even in overlay mode.
  const partitions=new Map<string,{kind:string;condition:string;count:number}>()
  for(const {kind,condition,status} of s.edges)if(status==='verified'&&!condition.includes('unknown')){
    const id=key(kind,condition)
    const item=partitions.get(id)
    if(item)item.count++
    else partitions.set(id,{kind,condition,count:1})
  }
  const basis=[...partitions.values()].sort((a,b)=>b.count-a.count||cmp(b.kind,a.kind)||cmp(b.condition,a.condition))[0]
  return {s,byRepo,roles,components,basis}
}
export type Index=ReturnType<typeof indexSnapshot>
export const uncertain=(e:{status:string})=>!['verified','declared','conflict'].includes(e.status)
const key=(...args:string[])=>JSON.stringify(args)
const rank=(state:string)=>['verified','declared','conflict','candidate','unknown','excluded'].indexOf(state)
function family(f:Fact,view:View):Family|undefined{
  switch(view){
    case 'components':return f.kind==='component'?'component':undefined
    case 'capabilities':return f.kind==='capability'?'ability':undefined
    case 'products':return f.attrs.resource_kind==='environment'&&['offer','demand'].includes(f.kind)?'environment':f.stage==='AR06'?(f.kind==='product'?'product':f.kind==='environment'?'environment':'procedure'):undefined
    case 'specification':return f.kind==='deviation'||f.attrs.resource_kind==='requirement'&&f.kind==='demand'||f.kind==='obligation'||f.kind==='requirement'?'document':undefined
    case 'runtime':return (['runtime','data','observed','trace','runtime_binding'].includes(f.kind)||['offer','demand'].includes(f.kind)&&['abi','format','protocol'].includes(f.attrs.resource_kind))?'observation':undefined
    case 'impact':return f.stage==='AR09'||f.kind==='impact'?'observation':undefined
  }
}
const relationViews:Record<string,string[]>={runtime:['runtime','data','runtime_binding','observed','trace','abi','format','protocol'],specification:['requirement','implementation','specification','document','obligation'],products:['gn-external','product','build','delivery','install','tool','config','environment','file','directory','library','parameter','package'],impact:['impact','change']}
export function project(index:Index,filters:Filters):Graph{
  const {s,byRepo,roles,components}=index
  const {view,kind,condition,hidden,expanded,repo,weak,focus}=filters
  const nodes=new Map<string,Vertex>()
  const repoNode=new Map<string,string>()
  const edges=new Map<string,Arc>()
  let skipped=0,weakCount=0
  const overview=view==='overview'||view==='dependencies'
  const fits=(f:{kind:string;condition:string;status:string})=>{
    if(kind&&kind!==f.kind||condition&&condition!==f.condition){skipped++;return false}
    if(uncertain(f)){weakCount++;if(!weak)return false}
    return true
  }
  const addArc=(source:string,target:string,e:Omit<Edge,'source'|'target'>)=>{
    const id=key(source,target,e.kind,e.condition,e.status)
    const old=edges.get(id)
    if(!old)edges.set(id,{...e,id,source,target,supports:e.supports.slice(),internal:source===target})
    else {old.hidden=(old.hidden??0)+(e.hidden??0);for(const i of e.supports)old.supports.push(i)}
  }
  const active=s.repositories.filter(p=>!hidden.has(p.repo))
  const clusters=new Map<string,string[]>()
  const rolesById=new Map<string,string>()
  // Components in a filtered subgraph are no longer necessarily strongly connected.
  if(view==='overview'&&!hidden.size&&!kind&&!condition&&!repo){
    for(const group of s.scc)if(group.length>1){
      const sorted=group.slice().sort(cmp)
      if(!expanded.has(key('cycle',...sorted)))for(const r of sorted)clusters.set(r,sorted)
    }
  }
  const addRepo=(name:string)=>{
    if(repoNode.has(name))return repoNode.get(name)!
    const group=clusters.get(name)
    const id=group?key('cycle',...group):key('repo',name)
    repoNode.set(name,id)
    if(!nodes.has(id)){
      const members=group??[name]
      const facts=group?members.flatMap(r=>byRepo.get(r)??[]):byRepo.get(name)??[]
      const candidates=(roles.get(name)??[]).map(i=>s.facts[i]).filter(f=>!uncertain(f))
      const role=candidates.find(f=>f.attrs.priority==='primary')??candidates[0]
      if(!group&&role?.object)rolesById.set(id,role.object)
      const pin=s.repositories.find(p=>p.repo===name)
      const layer=(overview||view==='impact')&&Object.hasOwn(s.levels,name)?-s.levels[name]:0
      const note=group?group.slice(0,2).join(' · '):(view==='dependencies'&&pin?pin.commit.slice(0,12):role?.attrs.description||role?.object)||(pin?((s.counts?.[name]?.component??components.get(name)?.length??0)+' 个组件'):'未绑定')
      nodes.set(id,{id,title:group?group[0]+' +'+(members.length-1):name,members,family:group?'assembly':pin?'repository':'external',
        layer,note,facts,group:group?id:undefined})
    }
    return id
  }
  if(overview)for(const p of active)if(!repo||repo===p.repo)addRepo(p.repo)
  const allowed=relationViews[view]
  for(const e of s.edges){
    if(!overview&&view!=='impact'&&!allowed?.includes(e.kind))continue
    if(hidden.has(e.source)||hidden.has(e.target)||repo&&(view==='impact'?repo!==e.target:repo!==e.source&&repo!==e.target)){skipped++;continue}
    if(!fits(e))continue
    const source=addRepo(e.source),target=addRepo(e.target)
    addArc(source,target,e)
  }
  if(!overview){
    type Group={type:Family;name:string;items:number[];owner:string}
    const buckets=new Map<string,Group>()
    for(const p of active){
      if(repo&&repo!==p.repo)continue
      for(const i of byRepo.get(p.repo)??[]){
        const f=s.facts[i],type=family(f,view)
        if(!type||hidden.has(f.target_repo)||!fits(f))continue
        const name=f.attrs.kind||f.attrs.action||f.attrs.category||f.attrs.resource_kind||f.kind
        const id=key('bundle',p.repo,type,name)
        let bucket=buckets.get(id)
        if(!bucket)buckets.set(id,bucket={type,name,items:[],owner:p.repo})
        bucket.items.push(i)
      }
    }
    for(const [group,{type,name,items,owner}] of buckets){
      const parent=addRepo(owner)
      const grouped=items.length>6&&!expanded.has(group)
      for(const i of items){
        const f=s.facts[i]
        const id=grouped?group:key('fact',owner,type,f.kind,f.subject,f.object)
        let node=nodes.get(id)
        if(!node){
          node={id,title:grouped?label(name)+' · '+items.length:f.object||f.subject,family:type,members:[owner],layer:1,
            facts:[],note:grouped?owner:label(name)+' · '+owner,group:grouped?group:undefined}
          nodes.set(id,node)
        }
        node.facts.push(i)
        addArc(parent,id,{kind:f.kind,condition:f.condition,status:f.status,supports:[i]})
      }
    }
  }
  const seen=new Set<string>()
  for(const e of edges.values()){
    e.supports=Array.from(new Set(e.supports))
    seen.add(e.source);seen.add(e.target)
  }
  if(view==='overview'&&!repo){
    const loose=[...nodes.values()].filter(n=>!seen.has(n.id)&&n.family==='repository')
    // No proved dependency can also mean the adapters only observed
    // declarations. Keep the inventory useful, without promoting candidates.
    const buckets=new Map<string,Vertex[]>()
    for(const node of loose){
      const role=loose.length>12?rolesById.get(node.id)??'':''
      const group=buckets.get(role)??[]
      group.push(node);buckets.set(role,group)
    }
    for(const [role,items] of buckets){
      const id=key('loose',role)
      if(items.length<2||expanded.has(id)||!role&&!edges.size||items.length===active.length)continue
      for(const n of items)nodes.delete(n.id)
      nodes.set(id,{id,title:(role||'无可见连线')+' · '+items.length+' 仓',family:'assembly',
        members:items.flatMap(n=>n.members),note:role?'按职责归类 · 无可见连线':'展开查看各仓库',
        facts:items.flatMap(n=>n.facts),layer:0,group:id})
    }
  }
  const keep=new Set([focus])
  if(focus)for(const e of edges.values())if(e.source===focus||e.target===focus){keep.add(e.source);keep.add(e.target)}
  const connected=[...edges.values()].filter(e=>!focus||e.source===focus||e.target===focus)
    .sort((a,b)=>rank(a.status)-rank(b.status)||b.supports.length-a.supports.length||cmp(a.id,b.id))
  const visible=[...nodes.values()].filter(n=>!focus||keep.has(n.id)).sort((a,b)=>a.layer-b.layer||cmp(a.id,b.id))
  const ordered=overview&&!hidden.size&&!repo&&!focus?connected.filter(e=>!e.internal&&e.status==='verified'&&
    e.kind===index.basis?.kind&&e.condition===index.basis.condition):[]
  const outgoing=new Set(ordered.map(e=>e.source))
  const incoming=new Set(ordered.map(e=>e.target))
  return {nodes:visible,edges:connected,roots:visible.filter(n=>!incoming.has(n.id)&&outgoing.has(n.id)).map(n=>n.id),
    hidden:skipped+edges.size-connected.length+(weak?0:weakCount),weak:weakCount}
}
// A small companion plate for reports. Choose a source in the same proved
// partition as the layering algorithm, then lay out only the direct fan-out.
// The two display lanes encode endpoint role, not global dependency depth.
export function directPlate(index:Index){
  const {basis}=index
  if(!basis)return
  const g=project(index,{...initial('dependencies'),kind:basis.kind,condition:basis.condition})
  const outgoing=new Map<string,Arc[]>()
  for(const e of g.edges){
    if(e.status!=='verified'||e.condition!==basis.condition||e.internal)continue
    const list=outgoing.get(e.source)??[]
    list.push(e)
    outgoing.set(e.source,list)
  }
  const selected=[...outgoing].sort(([a,ea],[b,eb])=>
    Number(g.roots.includes(b))-Number(g.roots.includes(a))||
    eb.length-ea.length||cmp(a,b))[0]
  if(!selected)return
  const [owner,all]=selected
  const edges=all.slice(0,8)
  const targets=new Set(edges.map(e=>e.target))
  const nodes=g.nodes.filter(n=>n.id===owner||targets.has(n.id)).map(n=>({...n,layer:n.id===owner?0:1}))
  return {graph:{nodes,edges,roots:g.roots,hidden:all.length-edges.length,weak:0},kind:basis.kind,total:all.length}
}
