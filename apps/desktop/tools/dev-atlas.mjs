// Only read through the session's own pin set. Client-supplied pins filter
// the publication; they cannot extend the grant, set a checkout or pick a DB.
import {createHash} from 'node:crypto'
import {normalizeDirs} from './dev-scope.mjs'
import {source} from './dev-source.mjs'
import {atlasPage} from './dev-discover-query.mjs'

const fail=code=>{throw Error(code)}
const safePath=s=>typeof s==='string'&&!/[\\\p{Cc}]/u.test(s)&&s.split('/').every(v=>v&&v!=='.'&&v!=='..')
const allowed=(pin,path)=>safePath(path)&&(!pin.includeDirs.length||pin.includeDirs.some(d=>path.startsWith(d+'/')))
const identity=p=>JSON.stringify([p.repo,p.commit,p.branch,p.includeDirs,p.url])

export async function atlas(session,args){
 const local=session.local
 if(!local?.size)fail('FORBIDDEN')
 const {repo,commit,path,pins:selection,offset=0,release}=args
 if(!Number.isSafeInteger(offset)||offset<0||(offset>0&&typeof release!=='string'))fail('BAD_FRAME')
 if(path!=null&&(!safePath(path)||typeof repo!=='string'||typeof commit!=='string'))fail('BAD_FRAME')
 if(selection!=null&&!Array.isArray(selection))fail('BAD_FRAME')
 const byName=new Map(),pins=[],selected=[]
 const requirePin=selection??[]
 for(const entry of local.values()){
  const {name,branches,url,includeDirs}=entry.item
  if(byName.has(name))fail('AMBIGUOUS')
  const requested=requirePin.filter(p=>p.name===name)
  if(requested.length>1)fail('AMBIGUOUS')
  const ref=requested[0]
  if(ref?.url!=null&&ref.url!==url)fail('STALE')
  const branch=ref?branches.find(x=>x.name===ref.branch&&x.commit===ref.commit)
    :repo===name?branches.find(x=>x.commit===commit&&(!args.branch||args.branch===x.name)):branches[0]
  if(!branch)fail('STALE')
  const pin={repo:name,branch:branch.name,commit:branch.commit,cwd:entry.offline??entry.repo,url,
    includeDirs:normalizeDirs(includeDirs)}
  byName.set(name,pin)
  pins.push(pin)
  if(!selection||ref)selected.push(pin)
 }
 if(selection&&(!selected.length||selected.length!==selection.length))fail('STALE')
 const scoped=new Set(selected)
 if(path!=null){
  const p=byName.get(repo)
  if(!p||!scoped.has(p)||p.commit!==commit||!allowed(p,path)||args.url&&args.url!==p.url)fail('FORBIDDEN')
 }
 let focus
 if(args.architectureRepo!==undefined||args.architectureCommit!==undefined){
  focus=byName.get(args.architectureRepo)
  if(!focus||!scoped.has(focus)||focus.commit!==args.architectureCommit||path!=null)fail('FORBIDDEN')
 }
 const id=createHash('sha256').update(JSON.stringify([pins.map(identity).sort(),selected.map(identity).sort()])).digest('hex')
 if(release&&release!==id)fail('STALE')
 const check=()=>{if(local!==session.local)fail('STALE')}
 const repositories=[]
 if(!offset){
  const queue=selected.entries()
  async function tree(){
   for(const [i,p] of queue){
    check()
    const {repo,commit,branch,url,includeDirs}=p
    const files=path==null?(await source(session,'source',{name:repo,url,commit,branch,path:null})).files:undefined
    check()
    repositories[i]={repo,commit,branch,url,includeDirs,files,
       web:url?.startsWith('https://')?url.replace(/\.git$/,''):undefined}
   }
  }
  await Promise.all(Array.from({length:Math.min(3,selected.length)},tree))
 }
 check()
 const page=atlasPage(pins,{repo,path,offset,batches:args.batches})
 const items=page.items.filter(row=>[row.from,row.to].every(point=>{
  const entry=byName.get(point.repo)
  return scoped.has(entry)&&entry.commit===point.commit&&allowed(entry,point.path)
 }))
 let layer
 if(focus&&!offset){
  const entry=[...local.values()].find(e=>e.item.name===focus.repo)
  const current=()=>{
   check()
   if(![...local.values()].includes(entry)||entry.item.name!==focus.repo||entry.item.url!==focus.url||
      (entry.offline??entry.repo)!==focus.cwd||
      !entry.item.branches.some(b=>b.name===focus.branch&&b.commit===focus.commit)||
      JSON.stringify(normalizeDirs(entry.item.includeDirs))!==JSON.stringify(focus.includeDirs))fail('STALE')
  }
  const {liveArchitecture}=await import('./dev-architecture.mjs')
  current()
  const manifest=repositories.find(r=>r.repo===focus.repo)
  if(manifest.files.some(path=>!allowed(focus,path)))fail('FORBIDDEN')
  layer=await liveArchitecture(entry,manifest,current)
  current()
  if(layer.incomplete)page.warnings=[...page.warnings,'部分架构来源暂不可用']
 }
 return {...page,...layer,items,release:id,repositories}
}
