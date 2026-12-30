import type {AtlasLink,AtlasSnapshot} from '@/api/atlasData'

export type Pin = {name:string;branch:string;commit:string;url?:string;workspace?:string;repository?:string}
export type Destination = {repo:string;branch?:string;commit:string;path:string;line:number;endLine?:number}
export type OpenSource = (target:Destination)=>boolean
export const categories = {
  'gn-external':'构建依赖',call:'跨仓调用',interface:'接口',docs:'文档之间',doccode:'文档与代码',reference:'本地关联',
}
export const kinds = Object.keys(categories) as (keyof typeof categories)[]
export function matchingPin<T extends Pin>(pins:readonly T[],target:Destination){
  const matches=pins.filter(pin=>pin.name===target.repo&&pin.commit===target.commit&&(!target.branch||pin.branch===target.branch))
  return matches.length===1?matches[0]:undefined
}

export function endpoints(e:AtlasLink){
  const from={repo:e.source,commit:e.sourceCommit,path:e.from,line:e.line,endLine:e.sourceLastLine,text:e.text}
  const to={repo:e.target,commit:e.targetCommit,path:e.to,line:e.endLine,endLine:e.targetLastLine,text:e.targetText}
  return {from,to}
}

// Scope both ends by repository name and immutable commit. Historical items
// stay distinguishable even when one checkout has the same filename.
export function filterLinks(snapshot:AtlasSnapshot,kind:keyof typeof categories|'',pending:boolean,version:string,keyword:string){
  const pins=new Map(snapshot.repositories.map(r=>[r.repo,r.commit]))
  const q=keyword.trim().toLowerCase()
  return snapshot.links.filter(e=>{
    if((kind&&e.kind!==kind)||e.status!==(pending?'candidate':'verified')||!pins.has(e.source)||!pins.has(e.target))return false
    const current=e.sourceCommit===pins.get(e.source)&&e.targetCommit===pins.get(e.target)
    if(version!=='all'&&current!==(version==='current'))return false
    return !q||[e.source,e.target,e.from,e.to,e.resource,e.text,e.targetText].some(s=>s?.toLowerCase().includes(q))
  })
}

export function searchPaths(snapshot:AtlasSnapshot,query:string){
  const hits:{repo:string;path:string}[]=[]
  const q=query.toLowerCase().trim()
  if(!q)return hits
  const seen=new Set<string>()
  function add(repo:string,path:string){
    const key=repo+'/'+path
    if(!seen.has(key)){seen.add(key);hits.push({repo,path})}
  }
  for(const r of snapshot.repositories)if(r.repo.toLowerCase().includes(q))add(r.repo,'')
  for(const r of snapshot.repositories){
    const prefix=r.repo.toLowerCase()+'/'
    const term=q.startsWith(prefix)?q.slice(prefix.length):q
    for(const f of r.files){
      const at=f.toLowerCase().indexOf(term)
      if(at<0)continue
      const slash=f.indexOf('/',at+term.length-1)
      if(slash>=0)add(r.repo,f.slice(0,slash+1))
      if(slash<0||q.includes('/'))add(r.repo,f)
      if(hits.length>=28)return hits
    }
  }
  return hits
}

// Each map node represents one revision. Preserve the order from the catalog
// and respect the current branch filter when it selects a single branch.
export function mapPins(pins:readonly Pin[],choices:ReadonlyMap<string,string>,query:string){
  const groups=new Map<string,Pin[]>()
  for(const pin of pins){
    if(!pin.commit)continue
    const group=groups.get(pin.name)??[]
    group.push(pin)
    groups.set(pin.name,group)
  }
  const selected:Pin[]=[]
  const multi:Pin[][]=[]
  for(const [name,group] of groups){
    const matched=query&&!name.toLowerCase().includes(query)?group.filter(pin=>pin.branch.toLowerCase().includes(query)):[]
    const options=matched.length?matched:group
    selected.push(options.find(pin=>pin.branch===choices.get(name))??options[0])
    if(options.length>1)multi.push(options)
  }
  return {selected,multi}
}
