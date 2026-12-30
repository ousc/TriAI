import {conditionalLinks} from './stackLinks'
import {stackSamples} from './stackSamples'
import type {Hierarchy,HierarchyNode} from './hierarchy'
import {stackFeatures,type Role} from './stackFeatures'
import type {AtlasSnapshot} from '../../api/atlasData'
import type {Fact,Snapshot} from './model'

export type StackSource={repo:string;commit:string;path:string;line:number;endLine?:number;text:string;label?:string}
export type StackItem={dependencySources?:Map<string,StackSource[]>;levelLabel?:string;levelBasis?:'dependency'|'role'|'conditional';id:string;name:string;role:string;kind:string;files:string[];sources:StackSource[];dependencies:string[]}
export type StackFeature={kind:string;name:string;sources:StackSource[]}
export type StackNode=StackItem & {
  category:HierarchyNode['kind'];path:string;parent:string|null;children:string[]
  directFiles:string[];shared:string[];directoryFiles:string[]
}
export type StackHierarchy={
  nodes:Map<string,StackNode>;roots:string[];shared:Map<string,string[]>
  revision?:string
}
export type StackModel={conditionalLinks?:{source:string;target:string;name:string;sources:StackSource[]}[];basis?:'dependency'|'role'|'unresolved'|'mixed'|'conditional';unplaced?:StackItem[];samples?:StackFeature[];hierarchy?:StackHierarchy;libraries?:StackFeature[];summary?:string;summarySource?:StackSource;repo:string;commit:string;layers:StackItem[][];tools:StackFeature[];interfaces:StackFeature[]}
const names:Record<string,string>={package:'软件包',module:'模块',namespace:'命名空间',component:'组件清单',project:'构建项目',
  library:'库',executable:'可执行目标',custom:'自定义目标',static_library:'静态库',shared_library:'共享库',source_set:'源码集',
  group:'目标组',action:'构建动作',action_foreach:'逐文件构建',copy:'复制目标',loadable_module:'动态模块',generated_file:'生成文件'}
function sources(f:Fact,label:string):StackSource[]{
  return f.evidence.map(e=>({...e.file,line:e.line,endLine:e.line+e.text.split('\n').length-1,text:e.text,label}))
}
function add(list:string[],s:string){if(!list.includes(s))list.push(s)}
function feature(map:Map<string,StackFeature>,kind:string,name:string,...witnesses:StackSource[]){
  const id=kind+'\0'+name
  if(!map.has(id))map.set(id,{kind,name,sources:witnesses})
}
// Iterative Kosaraju keeps mutually dependent components on a single row,
// even for graphs deeper than the JS call stack. Only a distinct DAG edge
// can increase the layer. Disconnected roots and isolates start together.
export function stackLayers(items:Map<string,StackItem>){
  const reverse=new Map<string,string[]>([...items.keys()].map(id=>[id,[]]))
  for(const item of items.values())for(const to of item.dependencies)reverse.get(to)!.push(item.id)
  const seen=new Set<string>(),order:string[]=[]
  for(const id of items.keys()){
    if(seen.has(id))continue
    seen.add(id)
    const stack=[{id,next:0}]
    while(stack.length){
      const frame=stack[stack.length-1]
      const out=items.get(frame.id)!.dependencies
      if(frame.next===out.length){order.push(frame.id);stack.pop();continue}
      const next=out[frame.next++]
      if(!seen.has(next)){seen.add(next);stack.push({id:next,next:0})}
    }
  }
  const groups=new Map<string,number>(),edges:Set<number>[]=[]
  for(const id of order.reverse()){
    if(groups.has(id))continue
    const group=edges.length
    edges.push(new Set())
    groups.set(id,group)
    const stack=[id]
    while(stack.length)for(const prev of reverse.get(stack.pop()!)!){
      if(!groups.has(prev)){groups.set(prev,group);stack.push(prev)}
    }
  }
  for(const item of items.values())for(const dep of item.dependencies){
    const from=groups.get(item.id)!,to=groups.get(dep)!
    if(from!==to)edges[from].add(to)
  }
  // Kosaraju enumerates the condensation graph in topological order.
  const depth=edges.map(()=>0)
  edges.forEach((out,i)=>{for(const to of out)depth[to]=Math.max(depth[to],depth[i]+1)})
  const rows:StackItem[][]=[]
  for(const item of items.values())(rows[depth[groups.get(item.id)!]]??=[]).push(item)
  return rows
}
export function stackModel(snapshot:AtlasSnapshot|Snapshot,repo:string):StackModel{
  const pin=snapshot.repositories.find(p=>p.repo===repo)
  const commit=pin?.commit??''
  const paths=new Set<string>(pin&&'files' in pin?pin.files:[])
  const facts=('facts' in snapshot?snapshot.facts:snapshot.architecture??[]).filter(f=>f.repo===repo&&f.stage==='AR02'&&
    f.evidence.length&&f.evidence.every(e=>e.file.repo===repo&&e.file.commit===commit))
  const items=new Map<string,StackItem>(),tools=new Map<string,StackFeature>(),interfaces=new Map<string,StackFeature>()
  const packages=new Map<string,Set<string>>()
  const owners=new Map<string,Set<string>>(),targets=new Map<string,Fact[]>()
  const own=(id:string,path:string)=>{
    if(!owners.has(path))owners.set(path,new Set())
    owners.get(path)!.add(id)
  }
  for(const f of facts){
    if(f.kind!=='component'||!['declared','candidate','verified'].includes(f.status))continue
    const kind=Object.hasOwn(names,f.attrs.kind)?names[f.attrs.kind]:'构建目标'
    const root=f.attrs.root||'根目录'
    const role=(f.status==='candidate'?'词法范围 · ':'')+kind+' · '+root+(f.condition?' · '+f.condition:'')
    const refs=sources(f,role)
    const files:string[]=f.attrs.members?JSON.parse(f.attrs.members):[]
    items.set(f.subject,{id:f.subject,name:f.object,role,kind,files,sources:refs,dependencies:[]})
    if(f.status==='declared'){
      if(f.attrs.kind==='package'){
        if(!packages.has(f.object))packages.set(f.object,new Set())
        packages.get(f.object)!.add(f.subject)
      }
      for(const file of files)own(f.subject,file)
      if(f.attrs.command){
        const list=targets.get(f.object)??[]
        list.push(f)
        targets.set(f.object,list)
      }

    }
  }
  const parents=new Map<string,Fact[]>()
  const ancestry=(dir:string)=>{
    const path=new Map<string,Fact[]>()
    const trail:Fact[]=[]
    while(!path.has(dir)){
      path.set(dir,trail.slice())
      const steps=parents.get(dir)
      if(steps?.length!==1)break
      trail.push(steps[0])
      dir=steps[0].attrs.root
    }
    return path
  }
  for(const f of facts)if(f.kind==='subdirectory'&&f.status==='declared'){
    const steps=parents.get(f.object)??[]
    steps.push(f)
    parents.set(f.object,steps)
  }
  for(const f of facts){
    const src=items.get(f.subject)
    if(!src||!['declared','verified'].includes(f.status))continue
    if(f.kind==='member'&&(!paths.size||paths.has(f.object))){
      add(src.files,f.object)
      if(!f.condition)own(src.id,f.object)
      continue
    }
    if(!['link','order','object-input'].includes(f.kind)||f.condition||f.attrs.configuration)continue
    const choices=targets.get(f.object)
    if(choices?.length!==1)continue
    const target=choices[0]
    if(target.condition||target.subject===src.id||target.attrs.kind==='imported')continue
    const trail:Fact[]=[]
    if(target.evidence[0].file.path===f.evidence[0].file.path){
      if(target.evidence[0].start>=f.evidence[0].start)continue
    }else{
      if(![target,f].every(x=>/(^|\/)CMakeLists\.txt$/.test(x.evidence[0].file.path)))continue
      const left=ancestry(f.attrs.root),right=ancestry(target.attrs.root)
      const common=[...left.keys()].find(p=>right.has(p))
      if(common===undefined)continue
      trail.push(...left.get(common)!,...right.get(common)!)
      if(trail.some(a=>a.condition&&trail.some(b=>b.condition==='!'+a.condition)))continue
    }
    add(src.dependencies,target.subject)
    const refs=[...sources(f,'构建声明 → '+target.object),
      ...trail.flatMap(step=>sources(step,'构建目录'+(step.condition?' · '+step.condition:''))),
      ...sources(target,'目标声明 · '+target.object)]
    src.sources.push(...refs)
    const witnesses=src.dependencySources??=new Map<string,StackSource[]>()
    witnesses.set(target.subject,[...witnesses.get(target.subject)??[],...refs])
  }
  const texts='texts' in snapshot?snapshot.texts as Record<string,string>:undefined
  const pins=new Map(snapshot.repositories.map(p=>[p.repo,p.commit]))
  if('links' in snapshot)for(const e of snapshot.links){
    if(e.status!=='verified'||e.target!==repo||e.targetCommit!==commit||pins.get(e.source)!==e.sourceCommit)continue
    const b={repo,commit,path:e.to,line:e.endLine,text:e.targetText,label:e.resource}
    const a={repo:e.source,commit:e.sourceCommit,path:e.from,line:e.line,text:e.text,label:e.resource}
    if(e.source!==repo){
      if(/(?:^|\/)(?:unittests?|tests?|examples?|samples?|fixtures|testdata|benchmarks?|mock)(?:\/|$)/i.test(e.to))continue
      if(e.kind==='interface'&&e.relation==='导入声明'){
        const name=e.targetText.match(/^\s*(?:macro\s+)?package\s+([\w.]+)/)?.[1]
        if(name)feature(interfaces,'跨仓导入的包',name,b,a)
      }else if(e.kind==='interface'&&e.relation==='共享版本接口')feature(interfaces,'共享版本接口',e.resource,b,a)
      continue
    }
    if(e.sourceCommit!==commit||!(e.kind==='call'||e.kind==='interface'&&e.relation==='导入声明'))continue
    const from=owners.get(e.from),to=owners.get(e.to)
    if(from?.size!==1||to?.size!==1)continue
    const src=items.get([...from][0])!,dst=items.get([...to][0])!
    if(e.kind==='interface'&&packages.get(dst.name)?.size!==1)continue
    if(src.id!==dst.id&&!src.dependencies.includes(dst.id)){
      src.dependencies.push(dst.id)
      src.sources.push(a,b)
      const witnesses=src.dependencySources??=new Map<string,StackSource[]>()
      witnesses.set(dst.id,[a,b])
    }
  }
  // Markdown headings describe documents. A file link or a shared directory
  // does not turn two chapters into a dependency.
  if(!items.size&&texts){
    // A guide index often distinguishes targets whose documents share a
    // generic H1. Retain the original section and exact local link together.
    const references=new Map<string,Map<string,StackSource[]>>()
    const guides=[...paths].filter(path=>/^readme(?:[._-]zh(?:[_-]cn)?)?\.md$/i.test(path))
    for(const path of guides){
      const body=texts[[repo,commit,path].join('/')]
      if(!body)continue
      let title='',at=0,fence=false
      for(const [i,line] of body.split('\n').entries()){
        if(/^\s*(?:\x60{3,}|~~~)/.test(line))fence=!fence
        if(fence)continue
        if(/^#{2,4}\s+/.test(line)){title=line;at=i+1;continue}
        if(!title)continue
        const target=line.match(/\[[^\]]+\]\((?:\.\/)?([.\w/-]+\.md)\)/)?.[1]
        if(!target||!paths.has(target))continue
        const group=references.get(target)??new Map<string,StackSource[]>()
        group.set(title,[
          {repo,commit,path,line:at,text:title,label:'指南主题'},
          {repo,commit,path,line:i+1,text:line,label:'索引条目'}])
        references.set(target,group)
      }
    }
    const titles=new Map<string,StackItem[]>()
    for(const path of paths){
      if(!/^(?:docs?|doc_en)\/.+\.md$/i.test(path))continue
      const body=texts[[repo,commit,path].join('/')]
      if(!body)continue
      const lines=body.split('\n')
      const n=lines.findIndex(line=>/^#{1,2}\s+\S/.test(line))
      if(n<0||lines.slice(0,n).some(line=>/^ *(?:```|~~~)/.test(line)))continue
      const title=(s:string)=>s.replace(/^#+\s+/,'').replace(/:en\{[^}]*\}:?/g,'').trim()
      const headings=references.get(path)
      const context=headings?.size===1?[...headings.values()][0]:undefined
      const name=context?title(context[0].text):title(lines[n])
      const sections=lines.slice(n+1).filter(line=>/^#{2,3}\s+\S/.test(line)).map(title)
      const id='doc:'+path
      items.set(id,{id,name:name||path,kind:'文档',files:[path],dependencies:[],
        role:sections.slice(0,3).join(' / ')||title(lines.slice(n+1).find(l=>l.trim()&&!l.startsWith(':'))||''),
        sources:[{repo,commit,path,line:n+1,text:lines[n],label:'文档标题'},...context??[]]})
      const peers=titles.get(name)??[]
      peers.push(items.get(id)!)
      titles.set(name,peers)
    }
    for(const peers of titles.values())if(peers.length>1)for(const item of peers){
      item.name=item.name+' · '+item.files[0].split('/').pop()!.replace(/\.md$/i,'').replace(/_/g,' · ')
    }
  }
  if(!items.size){
    for(const path of paths){
      const name=path.includes('/')?path.split('/')[0]:'根目录'
      const id=path.includes('/')?'dir:'+name:'root'
      if(!items.has(id))items.set(id,{id,name,kind:'目录',role:'按文件路径归组',files:[],sources:[],dependencies:[]})
      const item=items.get(id)!
      item.files.push(path)
      const body=texts?.[[repo,commit,path].join('/')]
      if(!item.sources.length&&body)item.sources.push({repo,commit,path,line:1,text:body.split('\n',1)[0]})
    }
  }
  const {roles,...intro}=stackFeatures(snapshot,repo,items,tools,interfaces)
  for(const item of items.values()){
    if(item.kind==='目录'||item.kind==='文档')continue
    item.sources=item.sources.filter(e=>!e.label?.startsWith('目录说明'))
    const declaration=item.sources[0]
    if(item.role.startsWith('所在目录'))item.role=declaration?.label??item.kind
    if(declaration&&(/(?:only|just)\s+for\s+(?:unit\s*)?tests?\b|\b(?:unit\s*)?tests?\s+only\b|仅(?:供|用于)测试/i.test(declaration.text)||/(?:^|\/)(?:(?:unit|integration|system)?tests?|examples?|samples?|fixtures|testdata|benchmarks?|mock)(?:\/|$)/i.test(declaration.path)||
       /\b(?:BUILD|ENABLE|WITH)_(?:TESTING|TESTS?|EXAMPLES?|BENCHMARKS?)\b/i.test(declaration.label??'')))item.role='测试与示例 · '+item.role
  }
  const archived=('hierarchy' in snapshot?snapshot.hierarchy:undefined)?.find(h=>h.repo===repo&&h.commit===commit)
  const hierarchy=projectHierarchy({repo,commit,items,paths,texts,roles,owners,archived})
  return stackLevel({...intro,conditionalLinks:conditionalLinks(repo,commit,texts,hierarchy),samples:stackSamples(repo,commit,paths,texts),repo,commit,hierarchy,layers:[],tools:[...tools.values()],interfaces:[...interfaces.values()]})
}

type TreeInput={
  repo:string;commit:string;items:Map<string,StackItem>;paths:Set<string>
  texts?:Record<string,string>;roles:Map<string,Role>;owners:Map<string,Set<string>>;archived?:Hierarchy
}
const parentPath=(path:string)=>path.slice(0,Math.max(0,path.lastIndexOf('/')))
const leafName=(path:string)=>path.slice(path.lastIndexOf('/')+1)
const groupKinds={subsystem:'子系统',group:'模块组',package:'子包',component:'组件'}

// Navigation for older snapshots only. Paths give containment, never
// dependencies, semantic ownership or a new declaration identity.
function localTree(items:Map<string,StackItem>):HierarchyNode[]{
  const tree:HierarchyNode[]=[]
  const dirs=new Map<string,number>()
  for(const item of items.values()){
    if(item.kind==='目录'){
      tree.push({kind:'subsystem',path:item.id==='root'?'':item.name,parent:null})
      continue
    }
    const anchor=item.sources.find(s=>!s.label?.startsWith('目录说明'))
    const path=parentPath(anchor?.path??item.files[0]??'')
    let parent:number|null=null
    if(items.size>6){
      const chain=path?path.split('/'):['']
      let dir=''
      for(const [i,part] of chain.entries()){
        dir=dir?dir+'/'+part:part
        let index=dirs.get(dir)
        if(index===undefined){
          index=tree.length
          dirs.set(dir,index)
          tree.push({kind:!i?'subsystem':i===1?'group':'package',path:dir,parent})
        }
        parent=index
      }
    }
    tree.push({kind:'component',path,parent,fact:item.id})
  }
  return tree
}

function projectHierarchy({repo,commit,items,paths,texts,roles,owners,archived}:TreeInput):StackHierarchy{
  const nodes=new Map<string,StackNode>(),roots:string[]=[],shared=new Map<string,string[]>()
  const tree:HierarchyNode[]=archived?.nodes.slice()??[]
  // A documentation-only repository has directory records, but no AR02
  // component identities. Attach its real document titles below those roots.
  if(!tree.length)tree.push(...localTree(items))
  else {
    const attached=new Set(tree.map(n=>n.fact))
    const dirIndex=new Map<string,number>()
    tree.forEach((n,i)=>{if(n.kind!=='component')dirIndex.set(n.path,i)})
    for(const item of items.values()){
      if(item.kind==='目录'||attached.has(item.id))continue
      const path=parentPath(item.sources.find(s=>!s.label?.startsWith('目录说明'))?.path??item.files[0]??'')
      let dir=path
      while(dir&&!dirIndex.has(dir))dir=parentPath(dir)
      tree.push({kind:'component',path,parent:dirIndex.get(dir)??null,fact:item.id})
    }
  }
  const ids=tree.map((n,i)=>n.fact??'directory:'+i+':'+n.path)
  const byPath=new Map<string,string>()
  const sourceFor=(p:string)=>{
    const text=texts?.[[repo,commit,p].join('/')]
    if(!text)return
    const line=text.split('\n',1)[0]
    return {repo,commit,path:p,line:1,text:line,label:'目录内文件'}
  }
  for(const [index,n] of tree.entries()){
    const id=ids[index],parent=n.parent===null?null:ids[n.parent]
    const item=n.fact?items.get(n.fact):undefined
    const role=roles.get(n.path)
    const sources:StackSource[]=item?.sources.slice()??[]
    if(!item){
      byPath.set(n.path,id)
      if(role)sources.push(role.source)
      if(n.source){
        const [path,line,text]=n.source
        sources.push({repo,commit,path,line,text,label:'目录声明'})
      }
      const sample=n.sample&&sourceFor(n.sample)
      if(!sources.length&&sample)sources.push(sample)
    }
    nodes.set(id,{
      id,parent,category:n.kind,path:n.path,children:[],
      name:item?.name??(leafName(n.path)||'根目录'),
      role:item?.role??role?.text??(n.path||'根目录'),
      kind:item?.kind??(n.source||role?groupKinds[n.kind]:'目录'),
      files:item?.files.slice()??[],sources,dependencies:item?.dependencies.slice()??[],
      directFiles:[],shared:[],directoryFiles:[],
    })
  }
  for(const node of nodes.values()){
    if(node.parent===null)roots.push(node.id)
    else nodes.get(node.parent)!.children.push(node.id)
  }
  // Preserve all owners. The source role of a path shared by two components
  // must never make one depend on the other.
  for(const [path,indices] of archived?.shared??[]){
    const all=owners.get(path)??new Set<string>()
    for(const i of indices)all.add(ids[i])
    owners.set(path,all)
  }
  for(const [path,all] of owners){
    const mapped=[...all].filter(id=>nodes.has(id))
    if(mapped.length>1)shared.set(path,mapped)
    for(const id of mapped){
      const node=nodes.get(id)!
      if(mapped.length===1)node.directFiles.push(path)
      else node.shared.push(path)
    }
  }
  for(const path of paths){
    if(owners.has(path))continue
    let dir=parentPath(path)
    while(dir&&!byPath.has(dir))dir=parentPath(dir)
    const id=byPath.get(dir)
    if(id===undefined)continue
    const node=nodes.get(id)!
    node.directoryFiles.push(path)
    if(!node.sources.length){
      const ref=sourceFor(path)
      if(ref)node.sources.push(ref)
    }
  }
  // Flatten unary directory runs only. Keep every concrete declaration and
  // preserve the full child path so expansion can return to the same location.
  for(const parent of nodes.values()){
    if(parent.category==='component'||parent.category==='package'&&items.has(parent.id))continue
    while(parent.children.length===1){
      const only=nodes.get(parent.children[0])!
      if(items.has(only.id)||!only.children.length||roles.has(only.path)||(only.children.length>1&&only.children.some(id=>nodes.get(id)?.kind==='软件包')))break
      parent.children=only.children
      for(const child of parent.children)nodes.get(child)!.parent=parent.id
      for(const path of only.directoryFiles)parent.directoryFiles.push(path)
      if(!parent.sources.length)parent.sources=only.sources
      nodes.delete(only.id)
    }
  }
  projectTopics(nodes,roots,items,roles)
  const queue=roots.slice()
  for(let i=0;i<queue.length;i++)for(const child of nodes.get(queue[i])!.children)queue.push(child)
  // Direct edges are still on their original components. For a collapsed
  // view, project each edge onto the first *different* pair below its LCA.
  const lineage=(id:string)=>{
    const line:string[]=[]
    let node=nodes.get(id)
    while(node){
      line.push(node.id)
      node=node.parent===null?undefined:nodes.get(node.parent)
    }
    return line.reverse()
  }
  for(const item of items.values()){
    if(!item.dependencies.length)continue
    const a=lineage(item.id)
    for(const dep of item.dependencies){
      const b=lineage(dep)
      let n=0
      while(n<a.length&&a[n]===b[n])n++
      if(n===a.length||n===b.length)continue
      const source=nodes.get(a[n])!
      add(source.dependencies,b[n])
      const refs=item.dependencySources?.get(dep)
      if(!refs?.length)continue
      const witnesses=source.dependencySources??=new Map<string,StackSource[]>()
      if(!witnesses.has(b[n]))witnesses.set(b[n],[])
      witnesses.get(b[n])!.push(...refs)
    }
  }
  for(const id of queue.reverse()){
    const node=nodes.get(id)!
    const files=new Set([...node.files,...node.directFiles,...node.directoryFiles,...node.shared])
    const common=new Set(node.shared)
    for(const child of node.children){
      const sub=nodes.get(child)!
      for(const p of sub.files)files.add(p)
      for(const p of sub.shared)common.add(p)
      if(sub.sources.length&&(!node.sources.length||node.sources[0].label==='目录内文件'&&sub.sources[0].label!=='目录内文件')){
        node.sources.unshift(sub.sources[0])
      }
    }
    if(node.dependencySources){
      const seen=new Set(node.sources)
      for(const refs of node.dependencySources.values())for(const ref of refs){
        if(!seen.has(ref)){node.sources.push(ref);seen.add(ref)}
      }
    }
    node.files=[...files];node.shared=[...common]
  }
  return {nodes,roots,shared,revision:archived?.revision}
}

// Promote only explicit component occurrences or matched package families.
// Path wrappers and auxiliary files stay reachable. Moving a browsing node
// never creates a new dependency. LCA projection runs after these changes.
function projectTopics(nodes:Map<string,StackNode>,roots:string[],items:Map<string,StackItem>,roles:Map<string,Role>){
  const at=(id:string)=>nodes.get(id)!
  const order=roots.slice()
  const docs=items.size>0&&[...items.values()].every(n=>n.kind==='文档')
  const secondary=/^(?:include|headers?|third[_-]?party|vendor|external|examples?|samples?|(?:unit|system|integration)?tests?|fixtures|benchmarks?|cmake|scripts?)$/i
  const detach=(n:StackNode)=>{
    const siblings=n.parent===null?roots:at(n.parent).children
    siblings.splice(siblings.indexOf(n.id),1)
  }
  // A package family is witnessed by a direct package declaration, plus
  // multiple subpackages whose exact qualified prefixes and roots agree.
  for(const id of order){
    const top=at(id)
    if(secondary.test(top.path)||items.has(id))continue
    const queue=top.children.slice()
    for(let i=0;i<queue.length;i++){
      const n=at(queue[i])
      if(items.has(n.id))continue
      const families=n.children.map(at).filter(c=>c.kind==='软件包')
      if(families.length===1){
        const prefix=families[0].name+'.'
        const children=n.children.map(at).filter(c=>!items.has(c.id)&&
          c.children.some(q=>at(q).kind==='软件包'&&at(q).name===prefix+leafName(c.path)))
        if(children.length>1){
          for(const child of children){
            detach(child)
            child.parent=id
            child.category='package'
            const declaration=child.children.map(at).find(c=>c.kind==='软件包'&&c.name===prefix+leafName(child.path))!
            child.kind='包组'
            if(!roles.has(child.path))child.role=declaration.name
            const witness=declaration.sources.find(s=>s.label?.startsWith('目录说明')!==true)
            if(witness)child.sources.push(witness)
            top.children.push(child.id)
          }
          continue
        }
      }
      for(const child of n.children)if(!items.has(child)&&!secondary.test(leafName(at(child).path)))queue.push(child)
    }
  }
  for(const id of order){
    const top=at(id)
    if(items.has(id))continue
    const wrapped=/^(src|source|sources|lib|libs|modules|packages)$/i.test(top.path)
    if(!docs&&!wrapped&&top.path!=='')continue
    if(!docs&&top.path==='lib'&&order.length>1&&top.children.length===1)continue
    const children=top.children.map(at)
    const promote=children.filter(n=>docs?n.kind==='文档'&&!/^docs?[_-][a-z]{2}$/i.test(top.path):
      !secondary.test(leafName(n.path))&&(!items.has(n.id)||!['自定义目标','构建项目'].includes(n.kind)))
    if(!promote.length)continue
    for(const child of promote){
      detach(child)
      child.parent=null
      roots.push(child.id)
    }
    if(!top.children.length&&!top.directoryFiles.length){
      detach(top);nodes.delete(id)
    }else{
      top.kind='辅助材料'
      top.name=top.path?top.path+' · 其他文件':'仓库资料'
    }
  }
  const extras=roots.map(at).filter(n=>!items.has(n.id)&&(docs||!n.path||secondary.test(leafName(n.path))||n.kind==='辅助材料'))
  if(extras.length&&extras.length<roots.length){
    const id='auxiliary:'+extras[0].id
    for(const n of extras){
      detach(n)
      n.parent=id
    }
    nodes.set(id,{id,name:'辅助材料',kind:'辅助材料',category:'group',path:'',parent:null,
      role:extras.map(n=>n.name).slice(0,4).join(' · '),children:extras.map(n=>n.id),
      directFiles:[],files:[],shared:[],directoryFiles:[],dependencies:[],sources:[]})
    roots.push(id)
  }
}

// Compute layout only for visible siblings. Other edges remain addressable in
// the unmodified hierarchy for navigation back out of a subtree.
export function stackLevel(model:StackModel,id?:string):StackModel{
  const h=model.hierarchy
  if(!h)return model
  const shown=new Set(id===undefined?h.roots:h.nodes.get(id)?.children??[])
  const visible=new Map<string,StackItem>()
  for(const key of shown){
    const n=h.nodes.get(key)!
    visible.set(key,{...n,dependencies:n.dependencies.filter(k=>shown.has(k)),
      dependencySources:n.dependencySources&&new Map([...n.dependencySources].filter(([id])=>shown.has(id)))})
  }
  return displayLayers(model,visible)
}

// This ordering is a presentation convention, never a dependency or a call.
// Use the actual role sentence or declaration kind, not a word in a directory.
function explicitRole(item:StackItem):[number,string]|undefined{
  if(item.role.startsWith('词法范围'))return
  if(item.kind==='组件清单')return [1,'组件声明']
  if(item.kind==='文档')return [0,'文档主题']
  if(item.kind==='可执行目标')return [0,'程序入口']
  if(item.kind==='包组'||item.kind==='软件包')return [2,'包声明']
  if(['静态库','共享库','库'].includes(item.kind))return [3,'库声明']
  const role=item.sources.find(s=>s.label?.startsWith('目录说明'))?.text
  if(!role)return
  if(/基础引擎|核心组件|底层支撑|基础设施|基础能力|基础组件|low.level infrastructure/i.test(role))return [3,'基础支撑']
  if(/命令行|流程驱动|用户入口|command.line/i.test(role))return [0,'程序入口']
  if(/提供.{0,8}服务|service provider/i.test(role))return [1,'服务职责']
  if(/标准库|核心库|公共包|standard library|public package/i.test(role))return [2,'公共库']
  if(/代码生成|语义分析|词法分析|语法分析|中间层|抽象语法树|内存管理|线程管理|code generation|semantic analysis/i.test(role))return [1,'处理模块']
}
function displayLayers(model:StackModel,visible:Map<string,StackItem>):StackModel{
  const active=new Set<string>()
  const auxiliary=(n:StackItem)=>n.kind==='辅助材料'||n.role.startsWith('测试与示例')
  for(const n of visible.values())if(!auxiliary(n))for(const dep of n.dependencies){
    if(auxiliary(visible.get(dep)!))continue
    active.add(n.id);active.add(dep)
  }
  const conditions=new Map<string,string[]>()
  // Never merge conditional links with confirmed edges or use them to reverse
  // a known direction. Only order otherwise isolated sibling pairs.
  for(const link of model.conditionalLinks??[]){
    const a=visible.get(link.source),b=visible.get(link.target)
    if(!a||!b||a===b||auxiliary(a)||auxiliary(b)||active.has(a.id)||active.has(b.id))continue
    if(!conditions.has(a.id))conditions.set(a.id,[])
    if(!conditions.has(b.id))conditions.set(b.id,[])
    add(conditions.get(a.id)!,b.id)
  }
  const graph=new Map<string,StackItem>(),isolates:StackItem[]=[],roles:StackItem[][]=[]
  for(const n of visible.values()){
    if(active.has(n.id)){
      graph.set(n.id,{...n,dependencies:n.dependencies.filter(id=>active.has(id)),levelBasis:'dependency',levelLabel:'依赖关系'})
      continue
    }
    if(conditions.has(n.id)){
      graph.set(n.id,{...n,dependencies:conditions.get(n.id)!,levelBasis:'conditional',levelLabel:'条件链接声明'})
      continue
    }
    const role=!auxiliary(n)&&explicitRole(n)
    if(role)(roles[role[0]]??=[]).push({...n,levelBasis:'role',levelLabel:role[1]})
    else isolates.push(n)
  }
  const layers=stackLayers(graph).map(row=>row.map(n=>n.levelBasis==='conditional'?{...n,dependencies:visible.get(n.id)!.dependencies}:n))
  const known=roles.filter(Boolean)

  if(!layers.length&&!known.length){
    const list=[...isolates].sort((a,b)=>Number(auxiliary(a))-Number(auxiliary(b)))
    return {...model,basis:'unresolved',unplaced:[],layers:list.length?[list]:[]}
  }
  if(!layers.length)return {...model,basis:'role',layers:known,unplaced:isolates}
  // Isolated roles cannot lengthen an observed chain. Show entry points at
  // the top and support at the bottom. Intermediate roles require a free row.
  for(const [rank,row] of roles.entries()){
    if(!row?.length)continue
    if(rank===0)layers[0].unshift(...row)
    else if(rank===3)layers[layers.length-1].push(...row)
    else if(layers.length>2)layers[Math.max(1,Math.min(layers.length-2,Math.round((layers.length-1)*rank/3)))].push(...row)
    else isolates.push(...row)
  }
  const basis=known.length||active.size&&conditions.size?'mixed':active.size?'dependency':'conditional'
  return {...model,basis,layers,unplaced:isolates}
}
