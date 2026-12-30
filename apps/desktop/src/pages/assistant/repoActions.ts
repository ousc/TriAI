import {ServiceError} from '../../api/contracts'
import {extensionPicker,gitAddress,publishedSelection,setupPicker,type SetupPicker,type SetupRepository,type SetupSelection,type SavedSetup} from '../../api/setup'
import {setupPort,selectManifest,exportRows} from './repositoryPort'
import {rememberManifest,restoreManifest,removePublished} from '../repositories/RepositoryManifest'
import {validBranch,validId,type SyncStatus} from '../repositories/sync'
import type {Session} from '../pulls/client'

const repository={type:'string',minLength:1,description:'Authorized repository ID from repository.list.'}
const strings={type:'array',minItems:1,items:{type:'string',minLength:1}}
export const repoActions={
  'repository.scan':{label:'扫描父目录',description:'Choose a parent and stage its immediate Git children for review.',properties:{},required:[],write:true},
  'repository.import':{label:'导入仓库清单',description:'Choose a JSON file and stage it for manual review and local rebinding.',properties:{},required:[],write:true},
  'repository.export':{label:'导出仓库清单',description:'Save portable repository and branch metadata without local paths.',properties:{},required:[],write:true},
  'repository.retry':{label:'重试打开或构建',description:'Retry the authorized saved setup without reading or replacing the draft.',properties:{},required:[],write:true},
  'repository.list':{label:'查看仓库',description:'List authorized repository IDs or pinned local selections.',
    properties:{},required:[],write:false},
  'repository.branches':{label:'查看跟踪分支',description:'Read tracked branches and pinned commits, not every remote ref.',
    properties:{repository},required:['repository'],write:false},
  'repository.sync':{label:'同步仓库',description:'Request one repository sync. Acceptance does not mean the index was published.',
    properties:{repository},required:['repository'],write:true},
  'repository.add':{label:'添加仓库并构建索引',description:'Use either local:true to open a folder picker or urls with distinct credential-free Git addresses. Supply branches in the same order. A sole branch is selected automatically. Confirm a previously staged selection by repeating the same source with explicit branches. Never pass filesystem paths.',
    properties:{local:{type:'boolean',enum:[true]},urls:{...strings,uniqueItems:true},branches:strings},required:[],write:true},
  'repository.update':{label:'更改跟踪分支',description:'Rebind an existing tracking ID to a branch, preserving its build profile and dependencies.',
    properties:{repository,tracking:{type:'string',minLength:1},branch:{type:'string',minLength:1}},
    required:['repository','tracking','branch'],write:true},
  'repository.remove':{label:'移除仓库',description:'Remove one repository from a multi-repository installation after native confirmation. Use a published[].id from repository.list. Rebuild for next launch. Working trees are untouched.',
    properties:{repository:{type:'string',pattern:'^selection:[1-9][0-9]*$'}},required:['repository'],write:true},
} as const

const invalid={error:'BAD_QUERY'}
const unavailable={error:'UNAVAILABLE'}
const denied={error:'FORBIDDEN'}
type Draft={key:string;rows:SetupRepository[]}
const drafts=new WeakMap<SetupPicker,Draft>()
const active=new WeakSet<SetupPicker>()
const listed=new WeakMap<Session,SavedSetup>()

function check(signal:AbortSignal,session?:Session){
  signal.throwIfAborted()
  if(session?.grant.aborted)throw new ServiceError('FORBIDDEN')
}

// The startup picker and the extension picker are separate capabilities. Do
// not call saved() to probe a live draft: it retires fresh directory grants.
async function add(args:Record<string,unknown>,session:Session|undefined,signal:AbortSignal){
  const local=args.local===true
  if(local?Object.hasOwn(args,'urls'):Object.hasOwn(args,'local'))return invalid
  const urls=local?[]:Array.isArray(args.urls)?Array.from(args.urls):[]
  if(!local&&(!urls.length||new Set(urls).size!==urls.length||
    !urls.every(url=>typeof url==='string'&&gitAddress(url)&&!/^ssh:\/\/(?!git@)[^/]*@/.test(url))))return invalid
  const branches=Array.isArray(args.branches)?Array.from(args.branches):[]
  if(Object.hasOwn(args,'branches')&&(branches.length!==(local?1:urls.length)||!branches.every(validBranch)))return invalid
  if(session?.remote)return denied
  const picker=session?extensionPicker():setupPicker()
  if(!picker?.save||!picker.build||picker.publishedOnly||(!local&&!picker.importGit))return unavailable
  if(active.has(picker))return {error:'BUSY'}
  const key=JSON.stringify([local,urls])
  const state=setupPort(picker)?.snapshot()
  if(state?.busy||state?.blocked||state?.saved)return {error:'BUSY'}
  let prior=drafts.get(picker)
  if(prior&&state&&state.rows!==prior.rows){drafts.delete(picker);prior=undefined}
  if(state?.draft&&!prior)return {error:'PENDING_SELECTION'}
  if(prior&&prior.key!==key)return {error:'PENDING_SELECTION',repositories:prior.rows.map(row=>row.name)}
  active.add(picker)
  try{
    let rows=prior?.rows
    if(!rows){
      // Keep the user's approval gesture active until the native picker opens.
      if(local){
        const row=await picker.pick()
        if(!row)return {error:'CANCELLED'}
        rows=[row]
      }else{
        const imported=await picker.importGit!(urls)
        if(!imported)return {error:'CANCELLED'}
        if(imported.length!==urls.length)return {error:'BAD_FRAME'}
        rows=imported
      }
      drafts.set(picker,{key,rows})
      setupPort(picker)?.stage(rows,rows.map((row,i)=>({name:row.name,url:urls[i]??null,branches:row.branches.map(t=>t.name)})))
    }
    check(signal,session)
    const selections:SetupSelection[]=[]
    for(const [i,row] of rows.entries()){
      const tip=branches.length?row.branches.find(t=>t.name===branches[i]):
        row.branches.length===1?row.branches[0]:undefined
      if(!tip)return {error:'BRANCH_REQUIRED',staged:true,repositories:rows.map(item=>({
        name:item.name,branches:item.branches.map(t=>t.name),
      }))}
      selections.push({branch:tip.name,commit:tip.commit})
    }
    // save() verifies every branch+commit and the number/order of native
    // grants. Never clear the user's existing draft on mismatch or failure.
    if(session){
      // Preserve the entire current catalog before reusing the extension slot.
      const current=await publishedSelection()
      check(signal,session)
      rememberManifest(current,restoreManifest(current))
    }
    const saved=await picker.save(selections)
    drafts.delete(picker)
    if(saved.repositories.length!==rows.length||saved.repositories.some((row,i)=>
      row.name!==rows[i].name||row.branch!==selections[i].branch||row.commit!==selections[i].commit))
      return {error:'BAD_FRAME'}
    const sources=rows.map((row,i)=>({
      name:row.name,url:urls[i]??null,branches:[...new Set([selections[i].branch,...row.branches.map(t=>t.name)])],
    }))
    rememberManifest(saved,sources,!!session)
    setupPort(picker)?.saved(saved,sources)
    try{
      check(signal,session)
      const result=await picker.build()
      setupPort(picker)?.finish(result)
      return {repositories:saved.repositories,files:result.files,spans:result.spans,restartRequired:!!session}
    }catch(error){
      setupPort(picker)?.finish(undefined,error)
      signal.throwIfAborted()
      return {error:code(error),saved:true,stage:'build',repositories:saved.repositories}
    }
  }catch(error){
    if(error instanceof Error&&['STALE','FORBIDDEN'].includes(error.message))drafts.delete(picker)
    throw error
  }finally{active.delete(picker)}
}

function code(error:unknown){
  if(error instanceof ServiceError)return error.code
  if(error instanceof Error&&/^[A-Z][A-Z_]{1,47}$/.test(error.message))return error.message
  return 'UNAVAILABLE'
}
function tracked(status:SyncStatus){
  return {repository:status.repository,revision:status.revision,defaultTracking:status.default_tracking,
    paused:status.paused,running:status.running,pending:status.manual_pending,failure:status.failure,
    branches:status.branches.map(row=>({tracking:row.tracking,selection:row.selection,
      publishedCommit:row.published_commit,remoteCommit:row.remote_commit,release:row.release,missing:row.missing}))}
}

export async function runRepo(action:string,args:Record<string,unknown>,session:Session|undefined,signal:AbortSignal){
  check(signal,session)
  if(!Object.hasOwn(repoActions,action)||!args||Array.isArray(args)||typeof args!=='object')return invalid
  const schema=repoActions[action as keyof typeof repoActions]
  if(Object.keys(args).some(key=>!Object.hasOwn(schema.properties,key))||
    schema.required.some(key=>!Object.hasOwn(args,key)))return invalid
  try{
    if(action==='repository.add')return await add(args,session,signal)
    const host=session?.management
    if(session?.remote||host?.grant.aborted||host&&host.workspace!==session?.workspace)return denied
    if(['repository.export','repository.import','repository.retry','repository.scan'].includes(action)){
      const picker=session?extensionPicker():setupPicker()
      if(!picker)return unavailable
      if(active.has(picker))return {error:'BUSY'}
      const port=setupPort(picker)
      const state=port?.snapshot()
      if(action==='repository.export'){
        if(session){
          const saved=await publishedSelection()
          check(signal,session)
          return await exportRows(restoreManifest(saved))
        }
        return state?.busy?{error:'BUSY'}:await exportRows(state?.portable??[])
      }
      if(!port||!state||state.blocked)return unavailable
      if(state.busy)return {error:'BUSY'}
      if(action==='repository.retry')return await port.retry()??unavailable
      if(state.draft||state.saved)return {error:'PENDING_SELECTION'}
      if(action==='repository.scan'){
        if(!picker.scan)return unavailable
        const result=await port.scan()
        check(signal,session)
        if(result&&typeof result==='object'&&'staged' in result)setupPort(picker)?.reveal()
        return result??{error:'SCAN_FAILED'}
      }
      const items=await selectManifest(signal)
      check(signal,session)
      if(!items)return {error:'CANCELLED'}
      const latest=setupPort(picker)
      const next=latest?.snapshot()
      if(!latest||!next||next.busy||next.blocked||next.saved||next.draft)return {error:'STALE'}
      if(!picker.importGit&&items.some(row=>row.url))return unavailable
      latest.importRows(items)
      latest.reveal()
      return {staged:items.length,confirmationRequired:true}
    }
    const {repository,tracking,branch}=args
    if(action!=='repository.list'&&(typeof repository!=='string'||!repository))return invalid
    if(action==='repository.remove'){
      if(!session||!extensionPicker())return unavailable
      const saved=listed.get(session)
      if(!saved)return {error:'LIST_REQUIRED'}
      if(saved.repositories.length<=1)return {error:'LAST_REPOSITORY'}
      const index=saved.repositories.findIndex((_,i)=>repository==='selection:'+(i+1))
      if(index<0)return invalid
      listed.delete(session)
      const result=await removePublished(saved,index)
      signal.throwIfAborted()
      return {repository,removed:saved.repositories[index].name,restartRequired:true,...result}
    }
    if(action==='repository.list'&&session&&extensionPicker()){
      listed.delete(session)
      try{
        const saved=await publishedSelection()
        check(signal,session)
        listed.set(session,saved)
        return {repositories:host?[...host.repositories]:[],
          published:saved.repositories.map((row,i)=>({id:'selection:'+(i+1),...row}))}
      }catch(error){
        check(signal,session)
        if(!host)throw error
        return {repositories:[...host.repositories],publishedError:code(error)}
      }
    }
    if(action==='repository.branches'&&session&&typeof repository==='string'&&repository.startsWith('selection:')){
      const saved=listed.get(session)
      if(!saved)return {error:'LIST_REQUIRED'}
      const match=saved.repositories.find((_,i)=>repository==='selection:'+(i+1))
      return match?{repository,source:'saved_selection',branches:[match]}:denied
    }
    if(!host){
      if(action!=='repository.list'&&action!=='repository.branches')return unavailable
      const picker=session?extensionPicker():setupPicker()
      if(!picker)return unavailable
      const state=setupPort(picker)?.snapshot()
      const saved=session?await publishedSelection():state?.saved
      check(signal,session)
      if(!saved){
        const staged=state??drafts.get(picker)
        if(!staged)return unavailable
        return {staged:!!staged.rows.length,busy:!!state?.busy,repositories:staged.rows.filter(row=>!repository||row.name===repository)
          .map(row=>({name:row.name,branches:row.branches.map(tip=>tip.name)}))}
      }
      if(action==='repository.list')return {repositories:saved.repositories}
      const matches=saved.repositories.filter(row=>row.name===repository)
      if(matches.length!==1)return matches.length?{error:'AMBIGUOUS'}:denied
      return {repository,source:'saved_selection',branches:[matches[0]]}
    }
    if(action==='repository.list')return {repositories:[...host.repositories]}
    if(typeof repository!=='string'||!host.repositories.includes(repository))return denied
    const scope={workspace:host.workspace,repository}
    const status=await host.request({...scope,action:'status'},signal)
    check(signal,session)
    if(action==='repository.branches')return tracked(status)
    const revision=status.revision
    if(action==='repository.sync'){
      if(status.paused||!status.branches.length)return {error:status.paused?'PAUSED':'NO_TRACKING'}
      if(status.running||status.manual_pending)return {requested:false,...tracked(status)}
      const result=await host.request({...scope,revision,action:'sync'},signal)
      check(signal,session)
      return {requested:true,...tracked(result)}
    }
    if(action!=='repository.update'||typeof tracking!=='string'||!validId(tracking)||
        typeof branch!=='string'||!validBranch(branch))return invalid
    const current=status.branches.find(row=>row.tracking===tracking)
    if(!current)return {error:'UNKNOWN_TRACKING'}
    if('branch' in current.selection&&current.selection.branch===branch)return {changed:false,...tracked(status)}
    const result=await host.request({...scope,revision,action:'rebind',tracking,selection:{branch},
      profile:current.profile,dependencies:current.dependencies},signal)
    check(signal,session)
    const rebound=result.branches.find(row=>row.tracking===tracking)
    if(!rebound||!('branch' in rebound.selection)||rebound.selection.branch!==branch)return {error:'STALE_PARENT'}
    return {changed:true,...tracked(result)}
  }catch(error){
    signal.throwIfAborted()
    return {error:code(error)}
  }
}
