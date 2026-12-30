import {directoryFields,sameDirectories} from '../api/directoryScope'
import {BrowserTransfer} from '../pages/settings/Transfer'
import {pins,repositoryKey,trackedRepositories} from './local'
import {DesktopApproval} from '../pages/assistant/desktopTools'
import {browserPullActions} from './pullImport'
import {BrowserNavigation} from '../navigation/useSessionTab'
import {useIndexJobs} from './indexJobs'
import {useEffect,useState} from 'react'
import {localRepositories} from './local'
import {DesktopApp} from '../App'
import type {SetupPicker} from '../api/setup'
import {StartWorkspace} from '../pages/overview/StartWorkspace'
import {useRemote} from '../pages/settings/Remote'
import {destination} from '../ui/layout/WorkspaceViews'
import {WorkspaceHome} from '../pages/overview/WorkspaceHome'
import type {ManifestItem} from '../pages/repositories/RepositoryManifest'
import {BrowserAdd} from './Add'
import {BrowserCatalog} from './Catalog'
import {readCatalog,writeCatalog} from './storage'
import '../web/frame.css'

// Never present a browser manifest as a published desktop selection.
const unavailable=async():Promise<never>=>{throw new Error('UNAVAILABLE')}
const noLocalStore:SetupPicker={
  publishedOnly:true,
  saved:async()=>({repositories:[]}),
  pick:unavailable,
  clear:unavailable,
}

function initial(){
  try{return {rows:readCatalog(),error:''}}
  catch{return {rows:[],error:'无法读取仓库清单。请检查浏览器存储权限后刷新页面。'}}
}

function LocalCatalog(){
  const [{rows,error},setCatalog]=useState(initial)
  const index=useIndexJobs(rows)
  // Recover managed repositories added outside this tab without changing a
  // branch choice, resurrecting a revoked grant, or replacing an unsaved edit.
  useEffect(()=>{
    if(error)return
    let live=true
    void localRepositories().then(repos=>{
      if(!live)return
      const current=readCatalog()
      const seen=new Set(current.map(repositoryKey))
      const added=repos.filter(r=>!seen.has(repositoryKey(r))&&r.branches.length)
        .map(r=>({name:r.name,url:r.url??null,branches:r.branches.map(b=>b.name),...directoryFields(r.includeDirs)}))
      const byKey=new Map(repos.map(r=>[repositoryKey(r),r]))
      const restored=current.map(row=>{
        const managed=byKey.get(repositoryKey(row))
        return !managed||sameDirectories(row,managed)?row:
          {name:row.name,url:row.url,branches:row.branches,...directoryFields(managed.includeDirs)}
      })
      if(added.length||restored.some((row,i)=>row!==current[i]))setCatalog({rows:writeCatalog([...restored,...added]),error:''})
    }).catch(()=>{})
    return ()=>{live=false}
  },[error])
  const [adding,show]=useState<ManifestItem[]>()
  const [failure,warn]=useState('')
  function add(){warn('');show([])}
  return <BrowserTransfer.Provider value={{rows,load(items){warn('');show(items)},async revisions(){
    const access=await trackedRepositories(rows.map(({name,branches,url})=>({name,branches,...(url?{url}:{})})))
    const grants=new Map(access.map(repo=>[repositoryKey(repo),repo]))
    return rows.flatMap(row=>pins(row,grants))
  }}}>
  <StartWorkspace picker={noLocalStore} browser={{
    pulls:browserPullActions(index,next=>{
      if(error)throw Error(error)
      try{setCatalog({rows:writeCatalog(next),error:''})}catch{throw Error('清单未保存，请检查浏览器存储空间')}
    }),
    activity:index.activity,counts:index.counts,names:rows.map(row=>row.name),add,
    render:v=>{
      function save(next:ManifestItem[]){
        if(error){warn(error);return false}
        try{
          setCatalog({rows:writeCatalog(next),error:''})
          warn('')
          if(adding){show(undefined);v.go('repositories')}
          return true
        }catch{warn('清单未保存。请检查仓库地址、分支和浏览器存储空间。');return false}
      }
      return <>
        {(error||failure)&&!adding&&<p role="alert">{error||failure}</p>}
        {(v.current==='overview'||v.current==='stats')&&<WorkspaceHome {...v.dashboard}
          picker={noLocalStore} openRepos={()=>v.go('repositories')} openAgents={()=>v.go('integrations')}
          onAdd={add} draftRows={rows.map((row,i)=>({id:String(i),name:row.name,branch:row.branches.join('、'),
            rev:'',s:index.state(row),reason:index.state(row)===2?'尚未索引':''}))}/>}
        {destination(v.current)==='repositories'&&<BrowserCatalog onScope={index.changeScope} jobs={index.jobs} onRefresh={index.read} onIndex={index.start} rows={rows} save={save} onAdd={add} onImport={items=>{warn('');show(items)}}
          view={v.current} query={v.catalog.query} onView={v.go}/>}
        {adding&&<BrowserAdd initial={adding} onAuthorized={index.read} rows={rows} save={save} close={()=>show(undefined)} saveError={failure}/>}
      </>
    }
  }}/></BrowserTransfer.Provider>
}

export function BrowserWorkspace(){
  const remote=useRemote()
  return remote?<DesktopApp/>:<BrowserNavigation.Provider value={true}><DesktopApproval/><LocalCatalog/></BrowserNavigation.Provider>
}
