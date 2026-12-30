import {repositoryViewKey,useSessionTab} from '../../navigation/useSessionTab'
import {createContext,useCallback,useEffect,useMemo,useRef,useState} from 'react'
import {CommandDialog,Command,CommandInput,CommandList,CommandItem,CommandEmpty} from '@/preview/ui/command'
import {Inbox} from '../../pages/tasks/Inbox'
import type {CatalogFilter} from '../../pages/repositories/PublishedCatalog'
import {publishedSelection,type SetupPicker} from '../../api/setup'
import type {Route} from '../../navigation/routes'

const labels:Record<string,string>={chat:'对话',overview:'概览',stats:'使用统计',repositories:'仓库',pulls:'提交请求',schedule:'同步计划',integrations:'Agent 接入',codex:'Codex',claude:'Claude Code',notifications:'通知',settings:'设置'}
const filters:Record<string,CatalogFilter>={synced:'ready',updating:'running',issues:'attention',repositories:'all'}
const views={all:'repositories',ready:'synced',running:'updating',attention:'issues'}
const workspaceTabs=[...Object.keys(labels),...Object.keys(filters)]
type Counts=Record<CatalogFilter,number>
export const DashboardContext=createContext<{stats:boolean;inspectRepo?:(name:string,commit?:string,branch?:string)=>void;onCounts?:(n:Counts)=>void;onFilter?:(f:CatalogFilter)=>void}>({stats:false})
export function destination(view:string):Route['page']{
 if(Object.hasOwn(filters,view)||view==='schedule')return 'repositories'
 if(view==='codex'||view==='claude')return 'integrations'
 if(view==='chat'||view==='stats'||view==='notifications')return 'overview'
 return view as Route['page']
}
export function useViews(initial:string,move?:(page:Route['page'])=>void,picker?:SetupPicker,browser?:{names:string[];add:()=>void}){
 const [current,set]=useSessionTab<string>('page',initial,workspaceTabs)
 const browserMode=!!browser
 useEffect(()=>{
   if(browserMode&&destination(current)!=='repositories')try{
     sessionStorage.removeItem(repositoryViewKey)
   }catch{/* No saved repository view. */}
 },[browserMode,current])
 const [counts,count]=useState<Counts>()
 const [query,setQuery]=useState<{text:string;open?:boolean;commit?:string;branch?:string}>()
 const [search,show]=useState(false)
 const [addRequest,add]=useState(0)
 const [repos,list]=useState<string[]>([])
 const onCounts=useCallback((n:Counts)=>count(old=>old&&old.all===n.all&&old.ready===n.ready&&old.running===n.running&&old.attention===n.attention?old:n),[])
 const ref=useRef(move)
 ref.current=move
 const go=useCallback((next:string)=>{
   const page=destination(next)
   ref.current?.(page)
   setQuery(undefined);set(next)
   show(false)
   if(next==='codex'||next==='claude')window.dispatchEvent(new CustomEvent('triai:agent-select',{detail:next}))
 },[])
 useEffect(()=>{
   const choose=(event:Event)=>{
     const name=(event as CustomEvent).detail
     if(typeof name==='string'&&Object.hasOwn(labels,name))go(name)
   }
   window.addEventListener('triai:startup-page',choose)
   return ()=>window.removeEventListener('triai:startup-page',choose)
 },[go])
 useEffect(()=>{
   let live=true
   const load=picker?picker.saved?.():publishedSelection()
   void load?.then(data=>{
     if(!live||!data)return
     list(data.repositories.map(r=>r.name))
     const n=data.repositories.length
     count(old=>old??{all:n,ready:picker&&!picker.publishedOnly?0:n,running:0,attention:0})
   }).catch(()=>{})
   return ()=>{live=false}
 },[picker,search])
 const onFilter=useCallback((f:CatalogFilter)=>go(views[f]),[go])
 const catalog=useMemo(()=>({query,filter:filters[current]??'all',onFilter,onCounts,schedule:current==='schedule',onSchedule:()=>go('schedule'),onCloseSchedule:()=>go('repositories')}),[query,current,go,onFilter,onCounts])
 const inspectRepo=useCallback((text:string,commit?:string,branch?:string)=>{
   go('repositories')
   setQuery({text,open:true,commit,branch})
 },[go])
 const dashboard=useMemo(()=>({inspectRepo,stats:current==='stats',onCounts,onFilter}),[current,onCounts,onFilter,inspectRepo])
 const openSearch=useCallback(()=>show(true),[])
 const openAdd=useCallback(()=>{show(false);add(v=>v+1)},[])
 const menu=<CommandDialog title="快速查找" description="查找仓库或功能" open={search} onOpenChange={show}>
  <Command><CommandInput placeholder="查找仓库或功能"/><CommandList><CommandEmpty>无结果</CommandEmpty>
    {Object.entries(labels).map(([id,label])=><CommandItem key={id} onSelect={()=>go(id)}>{label}</CommandItem>)}
    {browser&&<CommandItem onSelect={()=>{show(false);browser.add()}}>添加仓库</CommandItem>}
    {(browser?.names??repos).map((name,i)=><CommandItem key={i} value={name+' '+i} onSelect={()=>{go('repositories');setQuery({text:name});requestAnimationFrame(()=>window.dispatchEvent(new CustomEvent('triai:catalog-search',{detail:name})))}}>{name}</CommandItem>)}
  </CommandList></Command>
 </CommandDialog>
 const inbox=<Inbox openSettings={()=>{try{sessionStorage.setItem('triai:settings-select','notifications')}catch{/* In-memory navigation still works. */}go('settings');window.dispatchEvent(new CustomEvent('triai:settings-select',{detail:'notifications'}))}} openRepos={()=>go('repositories')} openAgents={()=>go('integrations')} openSchedule={()=>go('schedule')}/>
 return {current,set,go,addRequest,catalog,dashboard,openSearch,openAdd,menu,inbox,counts:counts?[counts.ready,counts.running,counts.attention,counts.all]:undefined}
}
