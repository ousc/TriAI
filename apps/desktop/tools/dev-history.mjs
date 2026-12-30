// Repository and git are supplied by the authorized host, never by the browser.
// Keep the capability out of the serializable graph returned to the caller.
const capabilities=new WeakMap()
const oid=/^(?:[a-f0-9]{40}|[a-f0-9]{64})$/
const valid=value=>typeof value==='string'&&oid.test(value)
const fail=reason=>{throw Error(reason)}
const decoder=new TextDecoder('utf-8',{fatal:true,ignoreBOM:true})
const freeze=Object.freeze

function checked(graph,...ids){
  const state=capabilities.get(graph)
  if(!state||ids.some(id=>!state.byId.has(id)))fail('FORBIDDEN')
  return state
}

export async function historyGraph({repo,git,commit,refs}){
  if(!Array.isArray(refs)||!refs.length||!valid(commit)||
     refs.some(r=>!valid(r?.commit)||typeof r.name!=='string'||!r.name||/[\p{Cc}]/u.test(r.name)))fail('BAD_FRAME')
  if(!refs.some(r=>r.commit===commit))fail('FORBIDDEN')
  const tips=refs.map(({name,commit})=>freeze({name,commit}))
  const roots=[...new Set([commit,...tips.map(r=>r.commit)])]
  const byId=new Map()
  // Git otherwise omits real parent edges at a shallow boundary.
  if((await git(repo,'rev-parse','--is-shallow-repository')).toString().trim()!=='false')fail('SHALLOW')
  // Split only to fit command arguments and host buffers, never truncate a DAG.
  async function walk(ids,skip=0,limit=8192){
    let raw
    try{
      raw=await git(repo,'log','--topo-order','--no-show-signature','--no-notes','--no-decorate',
        '--no-color','--encoding=UTF-8','-z','--format=%H%x00%T%x00%P%x00%ct%x00%s',
        '--skip='+skip,'--max-count='+limit,...ids,'--')
    }catch(error){
      if(error.code==='ERR_CHILD_PROCESS_STDIO_MAXBUFFER'&&limit>1)return walk(ids,skip,Math.ceil(limit/2))
      throw error
    }
    const fields=raw.toString().split('\0')
    if(fields.pop()!=='' || fields.length%5)fail('UNAVAILABLE')
    for(let i=0;i<fields.length;i+=5){
      const id=fields[i],tree=fields[i+1],parents=fields[i+2]?fields[i+2].split(' '):[]
      const time=Number(fields[i+3])*1000
      if(!valid(id)||!valid(tree)||!parents.every(valid)||!Number.isSafeInteger(time)||Math.abs(time)>8640000000000000)fail('UNAVAILABLE')
      if(byId.has(id))continue
      const subject=Array.from(fields[i+4].replace(/[\p{Cc}\p{Cf}]/gu,' ').trim()).slice(0,240).join('')
      byId.set(id,{commit:id,tree,parents:freeze(parents),children:[],branches:[],time,subject})
    }
    if(fields.length===limit*5)await walk(ids,skip+limit,limit)
  }
  for(let start=0;start<roots.length;start+=256)await walk(roots.slice(start,start+256))
  for(const tip of tips){
    const node=byId.get(tip.commit)
    if(!node)fail('UNAVAILABLE')
    node.branches.push(tip.name)
  }
  for(const node of byId.values())for(const parent of node.parents){
    const prev=byId.get(parent)
    if(!prev)fail('UNAVAILABLE')
    prev.children.push(node.commit)
  }
  // Global child-before-parent order, also valid across batches of branch tips.
  const remaining=new Map(),nodes=[]
  for(const node of byId.values()){
    remaining.set(node.commit,node.children.length)
    if(!node.children.length)nodes.push(node)
    freeze(node.children);freeze(node.branches);freeze(node)
  }
  for(let i=0;i<nodes.length;i++)for(const parent of nodes[i].parents){
    remaining.set(parent,remaining.get(parent)-1)
    if(remaining.get(parent)===0)nodes.push(byId.get(parent))
  }
  if(nodes.length!==byId.size)fail('UNAVAILABLE')
  const graph=freeze({commit,tips:freeze(tips),nodes:freeze(nodes)})
  capabilities.set(graph,{byId,repo,git,sizes:new Map(),diffs:new Map()})
  return graph
}

function invert(files){
  return files.map(({path,oldOid,newOid,oldMode,newMode,kind})=>freeze({
    path,oldOid:newOid,newOid:oldOid,oldMode:newMode,newMode:oldMode,
    kind:kind==='added'?'deleted':kind==='deleted'?'added':kind,
  }))
}

async function changes(state,from,to,path){
  const {git,repo,byId,diffs}=state
  const a=from===null?null:byId.get(from).tree,b=byId.get(to).tree
  if(a===b)return []
  const key=JSON.stringify([a,b,path])
  if(diffs.has(key))return diffs.get(key)
  const reverse=diffs.get(JSON.stringify([b,a,path]))
  if(reverse)return invert(reverse)
  const args=a?[a,b]:['--root',to]
  const raw=await git(repo,'--literal-pathspecs','diff-tree','-r','--raw','-z','--no-commit-id','--no-abbrev',
    '--no-ext-diff','--no-textconv','--no-renames','--ignore-submodules=none',...args,'--',...(path?[path]:[]))
  const rows=decoder.decode(raw).split('\0')
  if(rows.pop()!==''||rows.length%2)fail('UNAVAILABLE')
  const files=[]
  for(let i=0;i<rows.length;i+=2){
    const m=/^:([0-7]{6}) ([0-7]{6}) ([a-f0-9]+) ([a-f0-9]+) ([ADMT])$/.exec(rows[i])
    if(!m||!valid(m[3])||!valid(m[4])||!rows[i+1])fail('UNAVAILABLE')
    if(path&&rows[i+1]!==path)continue
    const [,oldMode,newMode,oldOid,newOid,status]=m
    files.push(freeze({path:rows[i+1],oldMode:status==='A'?null:oldMode,newMode:status==='D'?null:newMode,
      oldOid:status==='A'?null:oldOid,newOid:status==='D'?null:newOid,
      kind:status==='A'?'added':status==='D'?'deleted':status==='T'?'type':'modified'}))
  }
  if(diffs.size>=256)diffs.delete(diffs.keys().next().value)
  if(files.length<=4096)diffs.set(key,freeze(files))
  return files
}

function checkPath(path){
  if(path!=null&&(typeof path!=='string'||!path||path.includes('\0')||path.startsWith('/')||
    path.split('/').some(p=>!p||p==='.'||p==='..')))fail('BAD_FRAME')
}

export async function treeDiff({graph,from,to,path}){
  const state=checked(graph,from,to)
  checkPath(path)
  const files=await changes(state,from,to,path)
  return {from,to,files,cost:files.length}
}

// Cost model: one operation per path and the bytes of distinct changed blobs
// on both sides. Renames and copies can reuse content by object identity.
async function measure(state,diff){
  const {repo,git,sizes}=state
  const old=new Map(),next=new Map()
  for(const row of diff.files){
    if(row.oldOid&&row.oldMode!=='160000')old.set(row.oldOid,row.path)
    if(row.newOid&&row.newMode!=='160000')next.set(row.newOid,row.path)
  }
  let cost=diff.files.length
  for(const [side,other,commit] of [[old,next,diff.from],[next,old,diff.to]]){
    let paths=[],bytes=0
    async function flush(){
      if(!paths.length)return
      const out=await git(repo,'--literal-pathspecs','ls-tree','-l','-z',commit,'--',...paths)
      for(const row of decoder.decode(out).split('\0')){
        if(!row)continue
        const m=/^[0-7]{6} blob ([a-f0-9]+) +([0-9]+)\t/.exec(row)
        if(!m||!valid(m[1]))fail('UNAVAILABLE')
        sizes.set(m[1],Number(m[2]))
      }
      bytes=0;paths=[]
    }
    for(const [id,path] of side){
      if(other.has(id)||sizes.has(id))continue
      if(bytes+Buffer.byteLength(path)>64000)await flush()
      paths.push(path);bytes+=Buffer.byteLength(path)+1
    }
    await flush()
    for(const id of side.keys()){
      if(other.has(id))continue
      if(!sizes.has(id))fail('UNAVAILABLE')
      cost+=sizes.get(id)
      if(!Number.isSafeInteger(cost))fail('TOO_LARGE')
    }
  }
  return cost
}

export async function chooseBaseline({graph,target,snapshots}){
  const state=checked(graph,target)
  if(!Array.isArray(snapshots))fail('BAD_FRAME')
  let best
  const candidates=[...new Set(snapshots)].filter(id=>state.byId.has(id)).sort()
  if(candidates.includes(target))return {commit:target,cost:0,diff:await treeDiff({graph,from:target,to:target})}
  for(const commit of candidates){
    const diff=await treeDiff({graph,from:commit,to:target})
    if(best&&diff.files.length>=best.cost)continue
    const cost=await measure(state,diff)
    if(!best||cost<best.cost)best={commit,cost,diff}
    if(cost===0)break
  }
  return best
}

function ancestors(byId,id){
  const seen=new Set([id])
  for(const node of seen)for(const parent of byId.get(node).parents)seen.add(parent)
  return seen
}

// Compare all parent edges of nodes unique to either history. Common ancestors
// stop propagation. The parent->child orientation is independent of query order.
export async function evolution({graph,from,to,path}){
  const state=checked(graph,from,to)
  checkPath(path)
  const left=ancestors(state.byId,from),right=ancestors(state.byId,to)
  const work=[]
  for(const node of graph.nodes){
    if(left.has(node.commit)===right.has(node.commit))continue
    for(const parent of node.parents.length?node.parents:[null]){
      work.push({from:parent,to:node.commit,side:left.has(node.commit)?'from':'to'})
    }
  }
  work.reverse()
  const edges=[]
  let next=0
  async function worker(){
    while(next<work.length){
      const i=next++,edge=work[i]
      const files=await changes(state,edge.from,edge.to,path)
      if(files.length)edges[i]={...edge,files,cost:files.length}
    }
  }
  await Promise.all(Array.from({length:Math.min(4,work.length)},worker))
  return {from,to,edges:edges.filter(Boolean)}
}
