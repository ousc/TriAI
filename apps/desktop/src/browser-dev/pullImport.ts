import {authorizeLocal,localRepositories,repositoryKey} from './local'
import {pullPin,type PullActions,type PullPin} from '../pages/repositories/pullImport'
import {readCatalog} from './storage'
import type {useIndexJobs} from './indexJobs'

function remote(url?:string|null){
 const match=url?.match(/^(?:https:\/\/|ssh:\/\/(?:git@)?|git@)(github\.com|gitcode\.com)[/:]([\w.-]+\/[\w.-]+)\/?$/i)
 if(!match)return
 const host=match[1].toLowerCase(),repo=match[2].replace(/\.git$/,'')
 return host+'/'+(host==='github.com'?repo.toLowerCase():repo)
}
export async function locate(input:PullPin){
 const pin=pullPin(input),id=remote(pin.url)
 if(!id)throw Error('仓库来源无效')
 const repos=(await localRepositories()).filter(repo=>remote(repo.url??repo.origin)===id)
 if(repos.length>1)throw Error('仓库来源重复，请核对仓库清单')
 const repo=repos[0]
 const exact=repo?.branches.some(b=>b.name===pin.branch&&b.commit===pin.commit)
 return {pin,repo,exact}
}
export function browserPullActions(index:ReturnType<typeof useIndexJobs>,save:(rows:ReturnType<typeof readCatalog>)=>void):PullActions{
 const done=(repo:{name:string;url?:string},pin:PullPin)=>index.jobs.some(job=>repositoryKey(job)===repositoryKey(repo)&&
  job.branch===pin.branch&&job.commit===pin.commit.toLowerCase()&&job.status==='done'&&(job.sharedSnapshot||(job.approvedFiles??0)>0))
 return {
  async getKnowledgeStatus(input){
   const {repo,exact,pin}=await locate(input)
   if(!exact)return 'missing'
   if(done(repo,input))return 'existing'
   return index.jobs.some(job=>repositoryKey(job)===repositoryKey(repo)&&job.branch===pin.branch&&
    job.commit===pin.commit&&(job.status==='running'||job.status==='done'))?'pending':'missing'
  },
  async onAddToKnowledge(targets){
   if(targets.length!==1)throw Error('请选择一个分支')
   const {repo,pin,exact}=await locate(targets[0])
   if(exact&&done(repo,targets[0]))return 'existing'
   const {branch,commit}=pin
   const rows=readCatalog()
   const matches=rows.filter(row=>repo?repositoryKey(row)===repositoryKey(repo):remote(row.url)===remote(pin.url))
   if(matches.length>1)throw Error('仓库来源重复，请核对仓库清单')
   const existing=matches[0]
   const name=repo?.name??existing?.name??pin.name
   const local=!!repo&&!repo.url
   const url=repo?.url??repo?.origin??existing?.url??pin.url
   if(!exact){
    try{
     await authorizeLocal([],[{name,url,local,branches:[branch],pins:[{name:branch,commit}]}])
    }catch(e){
     if(e instanceof Error&&['STALE','BAD_BRANCH'].includes(e.message))throw Error('分支已更新，请刷新提交请求')
     throw Error('无法拉取仓库，请检查访问权限')
    }
   }
   // Re-read after fetch so unrelated catalog changes survive.
   const latest=readCatalog()
   const key=repositoryKey({name,url:local?null:url})
   const target=latest.find(row=>repositoryKey(row)===key)
   if(existing&&!target)throw Error('仓库已移除，请重新添加')
   if(target)target.branches=[...new Set([...target.branches,branch])]
   else latest.push({name,url:local?null:url,branches:[branch]})
   save(latest)
   await index.read([{name,branch,...(local?{}:{url})}])
   return 'added'
  }
 }
}
