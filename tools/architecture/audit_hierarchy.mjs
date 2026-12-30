// Run with Node --experimental-strip-types. This loads exactly the production
// decoder and hierarchy projection, without executing code from the package.
import {registerHooks} from 'node:module'
import {readFile} from 'node:fs/promises'
import {resolve} from 'node:path'
import {pathToFileURL} from 'node:url'
const base=process.argv[3]?pathToFileURL(resolve(process.argv[3])+'/'):new URL('../../apps/desktop/src/pages/architecture/',import.meta.url)
registerHooks({resolve(s,ctx,next){
  if(s.startsWith('.')&&ctx.parentURL?.startsWith(base.href)&&!s.endsWith('.ts'))s+='.ts'
  return next(s,ctx)
}})
const {decodeKnowledge}=await import(new URL('knowledge.ts',base))
const {stackModel}=await import(new URL('stackModel.ts',base))
const snapshot=await decodeKnowledge(new Blob([await readFile(process.argv[2])]))
const byRepo={},coverage={},total={}
function tally(obj,k,n=1){obj[k]=(obj[k]??0)+n}
for(const {repo,commit} of snapshot.repositories){
  const model=stackModel(snapshot,repo),tree=model.hierarchy
  const raw=snapshot.hierarchy?.find(r=>r.repo===repo)
  if(raw&&(!tree||tree.revision!==raw.revision))throw Error('unbound hierarchy '+repo)
  const metrics={unplaced:model.unplaced?.length??0,conditionalLinks:model.conditionalLinks?.length??0},levels=[],examples={},roots=[]
  const projected=new Set([...model.layers.flat(),...model.unplaced??[]].map(n=>n.id))
  if(tree.roots.some(id=>!projected.has(id)))throw Error('root absent from view '+repo)
  const rows=snapshot.architecture?.filter(f=>f.repo===repo&&f.kind==='component')??[]
  for(const f of rows){
    const kind=f.attrs.kind
    if(kind==='package'&&f.status==='declared')tally(metrics,'package')
    if(f.status==='candidate')tally(metrics,'scopeCandidate')
    if(f.status==='declared'&&(f.attrs.command||f.subject.startsWith('gn:')))tally(metrics,'buildDeclaration')
  }
  const lines=new Map()
  function valid(s){
    if(!s||s.repo!==repo||s.commit!==commit||!Number.isInteger(s.line)||s.line<1||typeof s.text!=='string'||!s.text.trim())return false
    if(!lines.has(s.path))lines.set(s.path,snapshot.texts[[repo,commit,s.path].join('/')]?.split('\n')??[])
    return lines.get(s.path)[s.line-1]?.includes(s.text.trim().split('\n')[0].trim())
  }
  function example(k,s){
    if(!valid(s))return
    tally(metrics,k)
    examples[k]??={path:s.path,line:s.line,text:s.text.slice(0,250)}
  }
  example('summary',model.summarySource)
  const entryFiles=new Set(),entryPoints=new Set()
  for(const item of [...model.tools,...model.interfaces,...model.libraries??[],...model.samples??[]]){
    const source=item.sources.find(valid)
    example(item.kind,source)
    if(model.interfaces.includes(item))example('interface',source)
    if(['公开接口声明','可执行目标','命令行入口','协议声明','RPC 服务','模块声明','组件接口','接口声明','导出声明'].includes(item.kind)){
      example('entryDeclaration',source)
      for(const s of item.sources.filter(valid)){
        entryFiles.add(s.path)
        entryPoints.add(JSON.stringify([s.path,s.line]))
      }
    }
  }
  const stack=tree.roots.map(id=>[id,0])
  const seen=new Set()
  while(stack.length){
    const [id,depth]=stack.pop(),n=tree.nodes.get(id)
    if(!n||seen.has(id))throw Error('invalid tree '+repo)
    seen.add(id)
    if(!depth)roots.push(n.name)
    const level=levels[depth]??={nodes:0,source:0,role:0,entry:0,relations:0}
    level.nodes++
    for(const k of n.children){
      if(tree.nodes.get(k)?.parent!==id)throw Error('invalid child '+repo)
      stack.push([k,depth+1])
    }
    const refs=n.sources.filter(valid)
    if(refs.length)level.source++
    const desc=refs.find(s=>/目录说明|职责|模块说明|包说明/.test(s.label??''))
    if(desc){level.role++;example('documentedRole',desc)}
    // Distinguish exact declared entry sites from files merely in the same subtree.
    if(n.files.some(p=>entryFiles.has(p)))tally(level,'containsEntryFile')
    const entry=refs.find(s=>entryPoints.has(JSON.stringify([s.path,s.line])))
    if(entry){level.entry++;example('entry',entry)}
    for(const k of n.dependencies){
      if(!tree.nodes.has(k))throw Error('unbound relation '+repo)
      level.relations++
    }
  }
  if(tree.nodes.size!==seen.size)throw Error('orphaned node '+repo)
  metrics.nodes=tree.nodes.size
  metrics.shared=tree.shared.size
  metrics.dependencies=levels.reduce((n,x)=>n+x.relations,0)
  metrics.nodesWithSource=levels.reduce((n,x)=>n+x.source,0)
  for(const [k,v] of Object.entries(metrics))if(v){tally(coverage,k);tally(total,k,v)}
  byRepo[repo]={commit,roots,levels,metrics,examples}
}
console.log(JSON.stringify({release:snapshot.release,repositories:snapshot.repositories.length,coverage,total,byRepo},null,2))
