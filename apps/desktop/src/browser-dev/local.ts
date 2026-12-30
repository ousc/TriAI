import {directoryFields,type DirectoryScope} from '../api/directoryScope'
import {gitAddress,type SetupRepository} from '../api/setup'
import {validBranch} from '../pages/repositories/sync'
import type {ManifestItem} from '../pages/repositories/RepositoryManifest'

type Identity={name:string;url?:string|null}
export type ManagedRepository=SetupRepository&DirectoryScope&{url?:string;repoId?:string;origin?:string}
type Remote=DirectoryScope&{name:string;url:string;branches:string[];pins?:{name:string;commit:string}[];local?:boolean}

// A remote display name may match another repository or a local folder.
export function repositoryKey({name,url}:Identity){
  return url==null?'local:'+name:'url:'+url
}

export function localRepositories(scan?:boolean){
  return scan===undefined?readRepos('local',{}):readRepos('pick',{scan})
}

// Only the original import can open a picker. Catalog reads use the managed copy.
export function trackedRepositories(tracked:(Identity&{branches:string[]})[]){
  return readRepos('local',{tracked})
}

async function readRepos(action:'local'|'pick',body:object):Promise<ManagedRepository[]>{
  const request=await fetch('/__triai/'+action,{
    method:'POST',credentials:'same-origin',redirect:'error',cache:'no-store',
    headers:{'Content-Type':'application/json','x-triai-dev':'1'},
    body:JSON.stringify(body),
  })
  const data=await request.json()
  if(data?.error==='CANCELLED')return []
  if(!request.ok||!Array.isArray(data?.result))throw Error(data?.error||'UNAVAILABLE')
  const names=new Set<string>()
  return data.result.map((repo:ManagedRepository)=>{
    if(repo?.url!=null&&(action==='pick'||typeof repo.url!=='string'||!gitAddress(repo.url)))throw Error('INVALID')
    if(typeof repo?.name!=='string'||!repo.name.trim()||/[\\/:\p{Cc}]/u.test(repo.name)
      ||names.has(repositoryKey(repo))||!Array.isArray(repo.branches))throw Error('AMBIGUOUS')
    names.add(repositoryKey(repo))
    const refs=new Set<string>()
    const branches=repo.branches.map(({name,commit})=>{
      if(!validBranch(name)||refs.has(name)||typeof commit!=='string'||!/^(?:[\da-f]{40}|[\da-f]{64})$/.test(commit))throw Error('INVALID')
      refs.add(name)
      return {name,commit}
    })
    const repoId=typeof repo.repoId==='string'&&/^[a-f0-9]{64}$/.test(repo.repoId)?repo.repoId:undefined
    return {...directoryFields(repo.includeDirs),name:repo.name,branches,...(repo.origin&&gitAddress(repo.origin)?{origin:repo.origin}:{}),...(repo.url?{url:repo.url}:{}),...(repoId?{repoId}:{})}
  })
}

// Remote aliases are display labels, never local source identities.
export function pins(row:ManifestItem,authorized:Map<string,ManagedRepository>){
  const wanted=new Set(row.branches)
  const repo=authorized.get(repositoryKey(row))
  if(!repo)return []
  const commits=new Map(repo.branches.map(ref=>[ref.name,ref.commit]))
  return [...wanted].flatMap(branch=>{
    const commit=commits.get(branch)
    return commit?[{name:row.name,branch,commit,...(row.url?{url:row.url}:{})}]:[]
  })
}

export async function authorizeLocal(items:{name:string;branch:string;commit:string;includeDirs?:string[]}[],remotes?:Remote[]){
 const response=await fetch('/__triai/authorize',{method:'POST',credentials:'same-origin',
   headers:{'Content-Type':'application/json','x-triai-dev':'1'},body:JSON.stringify({items,remotes})})
 const reply=await response.json()
 if(!response.ok||reply.result!==true)throw Error(reply.error||'UNAVAILABLE')
}
