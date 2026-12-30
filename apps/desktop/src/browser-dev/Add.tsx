import {directoryKey,directoryFields} from '../api/directoryScope'
import {useEffect,useMemo,useRef,useState} from 'react'
import {AddRepos} from '../pages/repositories/AddRepos'
import {checkRows,type GitRow} from '../pages/repositories/GitRows'
import type {ManifestItem} from '../pages/repositories/RepositoryManifest'
import type {SetupRepository} from '../api/setup'
import {authorizeLocal,localRepositories,trackedRepositories} from './local'

type Props={initial?:ManifestItem[];onAuthorized?:(items:{name:string;branch:string;url?:string;includeDirs?:string[]}[])=>void;saveError?:string;rows:ManifestItem[];save:(rows:ManifestItem[])=>boolean|void;close:()=>void}

const key=(url:string)=>url.trim().replace(/\/$/,'').replace(/\.git$/,'')
const identity=(url:string,branch:string)=>JSON.stringify([key(url),branch.trim()||'main'])

export function BrowserAdd({initial,rows,save,close,saveError,onAuthorized}:Props){
  const [directories,setDirectories]=useState(()=>new Map(rows.flatMap(row=>row.includeDirs?[[directoryKey(row.name,row.url),row.includeDirs] as const]:[])))
  const onDirectories=(key:string,dirs:string[])=>setDirectories(old=>new Map(old).set(key,dirs))
  const [draft,setDraft]=useState<GitRow[]>([])
  const [selected,select]=useState<SetupRepository[]>([])
  const [choices,choose]=useState<number[]>([])
  const [linked,setLinked]=useState<SetupRepository[]>([])
  const [linkedChoices,chooseLinked]=useState<number[]>([])
  const [busy,wait]=useState(false)
  const prepared=useRef('')
  const [failure,warn]=useState('')
  const [names,setNames]=useState(new Map<string,string>())
  const [notice,notify]=useState('')
  const existing=useMemo(()=>{
    const urls=new Map<string,string>(),pairs=new Set<string>()
    for(const item of rows){
      if(!item.url)continue
      urls.set(key(item.url),item.url)
      for(const branch of item.branches)pairs.add(identity(item.url,branch))
    }
    return {urls,pairs}
  },[rows])
  const checked=useMemo(()=>{
    const urls=new Map(existing.urls)
    const normalized=draft.map(({url,branch})=>{
      url=url.trim().replace(/\/$/,'')
      const id=key(url)
      if(!urls.has(id))urls.set(id,url)
      return {url:urls.get(id)!,branch:branch.trim()||(url?'main':'')}
    })
    const result=checkRows(normalized)
    normalized.forEach(({url,branch},i)=>{
      if(result.errors[i]||!url)return
      if(existing.pairs.has(identity(url,branch)))result.errors[i]='仓库与分支已在清单中'
      // The portable manifest strips SSH identities other than git.
      if(/^ssh:\/\/(?!git@)[^/]*@/.test(url))result.errors[i]='请使用 git 用户或省略 SSH 用户名'
    })
    return result
  },[draft,existing])
  // A file may finish loading after the user has edited the sheet.
  const latest=useRef({draft,existing})
  latest.current={draft,existing}
  const importedOnce=useRef(false)
  useEffect(()=>{
    if(initial?.length&&!importedOnce.current){
      importedOnce.current=true
      void load(initial)
    }
  },[initial])
  async function load(items:ManifestItem[]){
    if(busy)return
    notify('')
    setDirectories(old=>{
      const next=new Map(old)
      for(const item of items)if(item.includeDirs)next.set(directoryKey(item.name,item.url),item.includeDirs)
      return next
    })
    const locals=items.filter(item=>item.url===null)
    const additions:SetupRepository[]=[]
    let skipped=0
    if(locals.length){
      // A portable name alone cannot grant access. Only reuse an existing unique binding.
      const known=new Map<string,Set<string>|null>()
      for(const row of rows)if(row.url===null)known.set(row.name,known.has(row.name)?null:new Set(row.branches))
      for(const row of linked)known.get(row.name)?.add(row.branches[0].name)
      const tracked=locals.filter(row=>known.get(row.name))
      wait(true)
      try{
        const managed=tracked.length?await trackedRepositories(tracked):[]
        const copies=new Map(managed.filter(repo=>!repo.url).map(repo=>[repo.name,repo]))
        for(const {name,branches} of locals){
          const seen=known.get(name)
          for(const branch of branches){
            const ref=copies.get(name)?.branches.find(b=>b.name===branch)
            if(!seen||seen.has(branch)||!ref){skipped++;continue}
            seen.add(branch)
            additions.push({name,branches:[ref]})
          }
        }
      }catch{warn('未能读取仓库副本，请重试');return}
      finally{wait(false)}
      setLinked(previous=>[...previous,...additions])
      chooseLinked(previous=>[...previous,...additions.map(()=>0)])
    }
    const seen=new Set(latest.current.existing.pairs)
    for(const {url,branch} of latest.current.draft)seen.add(identity(url,branch))
    const imported:GitRow[]=[]
    const labels=new Map<string,string>()
    for(const item of items){
      if(!item.url)continue
      for(const branch of item.branches){
        const id=identity(item.url,branch)
        if(seen.has(id)){skipped++;continue}
        seen.add(id)
        labels.set(item.url,item.name)
        imported.push({url:item.url,branch})
      }
    }
    setNames(previous=>new Map([...previous,...labels]))
    setDraft(previous=>[...previous,...imported])
    warn('')
    notify('新增 '+(imported.length+additions.length)+' 项，已跳过 '+skipped+' 项')
  }
  async function pick(scan:boolean){
    if(busy)return
    wait(true);warn('');notify('')
    try{
      const picked=await localRepositories(scan)
      if(!picked.length)return
      prepared.current=''
      const updates=new Map(picked.map(repo=>[repo.name,repo]))
      const tracking=new Map(rows.filter(row=>row.url===null).map(row=>[row.name,row.branches[0]]))
      const previous=new Map(selected.map((repo,i)=>[repo.name,repo.branches[choices[i]]?.name]))
      const merged=new Map(selected.map(repo=>[repo.name,repo]))
      for(const [name,repo] of updates)if(repo.branches.length)merged.set(name,repo)
      const next=[...merged.values()]
      choose(next.map((repo,i)=>{
        if(!updates.has(repo.name))return choices[i]
        const preferred=previous.get(repo.name)??tracking.get(repo.name)
        for(const branch of [preferred,'main','master']){
          const n=repo.branches.findIndex(ref=>ref.name===branch)
          if(n>=0)return n
        }
        return 0
      }))
      select(next)
      if(picked.some(repo=>!repo.branches.length))warn('已跳过没有分支的仓库')
    }catch(e){
      const code=e instanceof Error?e.message:''
      const messages:Record<string,string>={
        AMBIGUOUS:'目录名称重复或无效',DUPLICATE:'已选择其他同名目录',
        NO_REPOSITORIES:'未找到 Git 仓库',BAD_REPOSITORY:'请选择包含提交的 Git 仓库',
        STORAGE_UNAVAILABLE:'本地存储不可用',STORE_INSIDE_REPOSITORY:'仓库与存储目录重叠',
      }
      warn(messages[code]??(scan?'无法扫描 Git 仓库':'无法读取仓库'))
    }finally{wait(false)}
  }
  async function submit(){
    if(busy||checked.errors.some(Boolean)||(!checked.grouped.size&&!selected.length&&!linked.length))return
    const additions=new Map(checked.grouped)
    const merged=rows.map(original=>{
      const item={...original}
      const branches=item.url&&additions.get(item.url)
      if(!item.url||!branches)return item
      additions.delete(item.url)
      return {...item,branches:[...new Set([...item.branches,...branches])]}
    })
    for(const [url,branches] of additions){
      const name=names.get(url)??url.split(/[/:]/).at(-1)!.replace(/\.git$/,'')
      merged.push({name,url,branches:[...branches]})
    }
    const slots=new Map<string,number>()
    merged.forEach((row,index)=>{
      if(row.url===null)slots.set(row.name,slots.has(row.name)?-1:index)
    })
    const indices=[...choices,...linkedChoices]
    for(const [i,repo] of [...selected,...linked].entries()){
      const branch=repo.branches[indices[i]]?.name
      if(!branch)return warn('未找到分支')
      const slot=slots.get(repo.name)
      if(slot===-1)return warn('同名本地仓库，请先移除重复记录')
      if(slot===undefined)merged.push({name:repo.name,url:null,branches:[branch]})
      else merged[slot]={...merged[slot],branches:[...new Set([branch,...merged[slot].branches])] }
    }
    function scope(name:string,url?:string|null){
      const key=directoryKey(name,url)
      return directoryFields(directories.get(key))
    }
    const affected=new Set([...selected,...linked].map(r=>directoryKey(r.name)))
    for(const url of checked.grouped.keys())affected.add(directoryKey('',url))
    for(const row of merged){
      if(!affected.has(directoryKey(row.name,row.url))||!directories.has(directoryKey(row.name,row.url)))continue
      const dirs=directories.get(directoryKey(row.name,row.url))!
      if(dirs.length)row.includeDirs=dirs
      else delete row.includeDirs
    }
    const items=selected.map(({name,branches},i)=>{
      const {name:branch,commit}=branches[choices[i]]
      return {name,branch,commit,...scope(name)}
    })
    const remotes=merged.flatMap(({name,url})=>{
      const branches=url&&checked.grouped.get(url)
      return url&&branches?[{name,url,branches:[...branches],...scope(name,url)}]:[]
    })
    // A failed catalog write can be retried without consuming the same picker grant twice.
    const signature=JSON.stringify([items,remotes])
    if((items.length||remotes.length)&&prepared.current!==signature){
      wait(true);warn('');notify(remotes.length?'正在拉取仓库…':'正在创建仓库副本…')
      try{
        await authorizeLocal(items,remotes.length?remotes:undefined)
        prepared.current=signature
      }catch(e){
        const messages:Record<string,string>={
          BAD_ADDRESS:'请检查仓库地址',BAD_BRANCH:'未找到分支，请检查分支名',
          FETCH_FAILED:'拉取失败，请检查仓库地址、网络和访问权限',
          STORAGE_UNAVAILABLE:'仓库缓存目录不可用',DUPLICATE:'已有同名仓库',
          STALE:'仓库或分支已变化，请核对后重试',BUSY:'仓库正在同步，请稍后重试',
        }
        warn(messages[e instanceof Error?e.message:'']??'未能创建仓库副本，请重试')
        return
      }finally{wait(false);notify('')}
    }
    if(save(merged)===false)return
    onAuthorized?.([
      ...items.map(({name,branch})=>({name,branch,...scope(name)})),
      ...linked.map(({name,branches})=>({name,branch:branches[0].name,...scope(name)})),
      ...remotes.flatMap(({name,url,branches})=>branches.map(branch=>({name,url,branch,...scope(name,url)}))),
    ])
  }
  return <AddRepos directories={directories} onDirectories={onDirectories} notice={notice} busy={busy} failure={failure||saveError||''} rows={draft} checked={checked}
    pick={()=>void pick(false)} scan={()=>void pick(true)} selected={[...selected,...linked]} sources={[]} choices={[...choices,...linkedChoices]} locate={[]} load={load}
    change={(next,indices)=>{choose(indices.slice(0,selected.length));chooseLinked(indices.slice(selected.length));setDraft(next);warn('');notify('')}} skip={()=>{}} close={close}
    submit={submit} build canImport warn={warn}/>
}
