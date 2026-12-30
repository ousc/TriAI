import {gitAddress,publishedSelection,type SetupPicker} from '../../api/setup'
import {setupPort} from '../assistant/repositoryPort'
import {rememberManifest,restoreManifest} from './RepositoryManifest'
import {validBranch} from './sync'

export type PullPin={provider:'github'|'gitcode';repo:string;branch:string;commit:string}
export type PullActions={
  onAddToKnowledge:(targets:PullPin[])=>Promise<'added'|'existing'|'opened'|void>
  getKnowledgeStatus:(target:PullPin)=>Promise<'existing'|'pending'|'missing'>
}

export function pullPin(input:PullPin){
 const {provider,repo,branch,commit}=input
 const url='https://'+provider+'.com/'+repo+'.git'
 if(!['github','gitcode'].includes(provider)||!gitAddress(url)||repo.split('/').length!==2||
    !validBranch(branch)||!/^(?:[a-f0-9]{40}|[a-f0-9]{64})$/i.test(commit)||/^0+$/.test(commit))
  throw Error('仓库来源或提交无效')
 return {url,branch,commit:commit.toLowerCase(),name:repo.split('/')[1]}
}

export function nativePullActions(picker:SetupPicker|undefined,extension:boolean):PullActions|undefined{
 if(!picker?.importGit||!picker.save||!picker.build||picker.publishedOnly)return
 const importGit=picker.importGit,save=picker.save,build=picker.build
 return {
  async getKnowledgeStatus(input){
   const {url,branch,commit}=pullPin(input)
   const bridge=(window as Window & {__TAURI_INTERNALS__?:{invoke:(op:string,args:object)=>Promise<unknown>}}).__TAURI_INTERNALS__
   if(extension&&bridge&&await bridge.invoke('triai_setup_extend',{op:'contains',params:{url,branch,commit}})===true)return 'existing'
   const state=setupPort(picker)?.snapshot()
   return state?.saved?.repositories.some((r,i)=>r.branch===branch&&r.commit===commit&&state.portable[i]?.url===url)?'pending':'missing'
  },
  async onAddToKnowledge(targets){
   if(targets.length!==1)throw Error('请选择一个分支')
   const {url,branch,commit}=pullPin(targets[0])
   const port=setupPort(picker),state=port?.snapshot()
   if(!state||state.busy||state.blocked||state.saved||state.draft)throw Error('请先完成当前仓库任务')
   try{
    // Keep the original user activation for the native pick operation.
    const imported=await importGit([url],{branch,commit})
    if(!imported)throw Error('CANCELLED')
    if(imported.length!==1||!imported[0].branches.some(b=>b.name===branch&&b.commit===commit)){
     setupPort(picker)?.stage(imported,imported.map(row=>({name:row.name,url,branches:[branch]})))
     setupPort(picker)?.reveal()
     throw Error('STALE')
    }
    if(extension){
     const current=await publishedSelection()
     rememberManifest(current,restoreManifest(current))
    }
    if(!setupPort(picker))throw Error('STALE')
    const sources=[{name:imported[0].name,url,branches:[branch]}]
    const saved=await save([{branch,commit}])
    rememberManifest(saved,sources,extension)
    setupPort(picker)?.saved(saved,sources)
    void build().then(result=>setupPort(picker)?.finish(result),error=>setupPort(picker)?.finish(undefined,error))
    return 'added'
   }catch(error){
    const code=error instanceof Error?error.message:error
    if(code==='STALE')throw Error('分支已更新，请刷新提交请求')
    if(code==='DUPLICATE')throw Error('仓库已添加，请检查跟踪分支')
    if(code==='CANCELLED')throw Error('已取消')
    throw Error('无法添加仓库，请检查分支和访问权限')
   }
  },
 }
}
