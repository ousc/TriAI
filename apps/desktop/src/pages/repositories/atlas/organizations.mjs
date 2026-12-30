// Repository ownership is independent of evidence, visibility and graph degree.
export function organizations(repositories){
  const groups=new Map()
  const labels=new Map()
  for(const {repo,web,url} of repositories){
    let host='',owner=''
    try{
      const remote=web||url||''
      const u=new URL(remote.replace(/^[\w.-]+@([^/:]+):([^/].*)$/,'ssh://$1/$2'))
      const parts=u.pathname.split('/').filter(Boolean)
      if(['https:','http:','ssh:','git:'].includes(u.protocol)&&u.host&&parts.length>=2){
        host=u.host.toLowerCase()
        owner=parts[0]
      }
    }catch{/* Local paths have no hosting namespace. */}
    const key=host+'/'+owner
    if(!groups.has(key)){
      groups.set(key,{host,owner,names:[]})
      labels.set(owner,(labels.get(owner)||0)+1)
    }
    groups.get(key).names.push(repo)
  }
  return [...groups.values()].map(({host,owner,names})=>({
    label:!owner?'组织未知':labels.get(owner)>1?host+'/'+owner:owner,
    names:names.sort()
  })).sort((a,b)=>b.names.length-a.names.length||a.label.localeCompare(b.label))
}

// Only confirmed cross-repository endpoints can connect an organization.
// Ignore direction for membership, keep the original directed edges for display.
export function connectivity(groups,links){
  const adjacency=new Map(),pending=new Set(),external=new Set(),owner=new Map()
  for(const group of groups)for(const name of group.names){
    owner.set(name,group)
    adjacency.set(name,new Set())
  }
  for(const {source:a,target:b,status} of links){
    if(a===b||!owner.has(a)||!owner.has(b))continue
    if(status==='candidate'){pending.add(a);pending.add(b);continue}
    if(status!=null&&status!=='verified')continue
    if(owner.get(a)!==owner.get(b)){external.add(a);external.add(b);continue}
    adjacency.get(a).add(b);adjacency.get(b).add(a)
  }
  return groups.map(group=>{
    const seen=new Set(),components=[],outside=[],unknown=[],open=[]
    for(const name of group.names){
      if(seen.has(name))continue
      if(!adjacency.get(name).size){
        const bucket=external.has(name)?outside:pending.has(name)?open:unknown
        bucket.push(name);continue
      }
      const queue=[name]
      seen.add(name)
      for(const cur of queue)for(const dest of adjacency.get(cur)){
        if(!seen.has(dest)){seen.add(dest);queue.push(dest)}
      }
      components.push(queue.sort())
    }
    components.sort((a,b)=>b.length-a.length)
    // Connectivity determines placement only. A missing edge says nothing
    // about whether these repositories actually depend on each other.
    const sections=[...components,outside,open,unknown].filter(names=>names.length).map(names=>({names}))
    return {...group,sections}
  })
}
