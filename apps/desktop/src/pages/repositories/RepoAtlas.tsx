import {BrowserNavigation} from '../../navigation/useSessionTab'
import {useBrowserRoute,routeTo} from '../../navigation/browserRoute'
import {LiveArchitecture} from '../architecture/RepositoryArchitecture'
import {useContext,useEffect,useLayoutEffect,useState,type ReactNode,useRef} from 'react'
import {ArrowLeft,Code2,Layers3,Workflow,Clock3,GitCompare} from 'lucide-react'
import {Tabs} from 'radix-ui'
import {Button} from '@/preview/ui/button'
import {AtlasFooter} from './AtlasFooter'
import {Input} from '../../components/ui/Fields'
import {AtlasCalls} from './AtlasCalls'
import {AtlasChanges} from './AtlasChanges'
import {AtlasRuntime} from './AtlasRuntime'
import './repo-atlas.css'

type Pin={onAtlasOpen?:import('./atlas/atlasModel').OpenSource;jump?:{path:string;line:number;endLine?:number};name:string;branch:string;commit:string;url?:string;workspace?:string;repository?:string}
type Props={pin:Pin;branches:string[];onBranch?:(branch:string)=>void;back:()=>void;files:readonly string[];actions?:ReactNode;indexed?:number;children:ReactNode}
type Detail={site?:{path:string;line?:number;column?:number};downstream?:{symbol:string;path:string;line:number}[];symbol:string;items:{path:string;line:number;column:number;owner?:string;indexed?:boolean;kind:'declaration'|'call'|'occurrence';text:string}[]}
const tabs=[['code','代码',Code2],['architecture','系统架构',Layers3],['calls','调用关系',Workflow],['runtime','运行时序',Clock3],['changes','版本变化',GitCompare]] as const

export function RepoAtlas({pin,branches,onBranch,back,files,actions,indexed,children}:Props){
 const [detail,setDetail]=useState<Detail>({symbol:'',items:[]})
 const key='triai.atlas.tab'
 const browser=useContext(BrowserNavigation)
 const route=useBrowserRoute()
 const [localTab,select]=useState(()=>{
   if(pin.jump)return 'code'
   try{
     const last=JSON.parse(sessionStorage.getItem(key)??'null')
     if(last?.name===pin.name&&last.commit===pin.commit&&last.url===pin.url&&last.branch===pin.branch&&tabs.some(t=>t[0]===last.tab))return String(last.tab)
   }catch{}
   return 'code'
 })
 const tab=browser?(tabs.find(t=>t[0]===route.get('tab'))?.[0]??'code'):localTab
 function setTab(next:string){
   if(browser)routeTo({tab:next==='code'?undefined:next})
   else select(next)
 }
 useEffect(()=>{
   if(browser)return
   try{sessionStorage.setItem(key,JSON.stringify({name:pin.name,branch:pin.branch,url:pin.url,commit:pin.commit,tab}))}catch{}
 },[tab,pin])
 useEffect(()=>{if(pin.jump)setTab('code')},[pin.jump])
 const goBack=useRef(back)
 goBack.current=back
 useLayoutEffect(()=>{
   const close=()=>goBack.current()
   const update=(e:Event)=>setDetail((e as CustomEvent<Detail>).detail)
   const calls=()=>setTab('calls')
   const name=(detail:string)=>window.dispatchEvent(new CustomEvent('triai:atlas-name',{detail}))
   name(pin.name)
   window.addEventListener('triai:atlas-close',close)
   window.addEventListener('triai:symbol-detail',update)
   window.addEventListener('triai:show-calls',calls)
   return ()=>{
     name('')
     window.removeEventListener('triai:atlas-close',close)
     window.removeEventListener('triai:symbol-detail',update)
     window.removeEventListener('triai:show-calls',calls)
   }
 },[pin.name])
 function visit(path:string,line:number,symbol?:string,column?:number){
   setTab('code')
   requestAnimationFrame(()=>window.dispatchEvent(new CustomEvent('triai:atlas-visit',{detail:{path,line,symbol,column}})))
 }
 const [outline,setOutline]=useState<{path:string;items:{symbol:string;kind:string;line:number;column:number}[]}>({path:'',items:[]})
 const [query,setQuery]=useState('')
 useEffect(()=>{
   function change(e:Event){setOutline((e as CustomEvent).detail);setQuery('')}
   window.addEventListener('triai:atlas-outline',change)
   return ()=>window.removeEventListener('triai:atlas-outline',change)
 },[])
 const results=outline.items.filter(item=>item.symbol.toLowerCase().includes(query.trim().toLowerCase()))
 return <div className="repo-detail repo-atlas">
   <Tabs.Root value={tab} onValueChange={setTab} style={{display:'contents'}}>
     <div className="atlas-head">
       <Button variant="ghost" size="sm" onClick={back} title="返回仓库" aria-label="仓库"><ArrowLeft/><span>仓库</span></Button>
       <AtlasFooter pin={pin} files={files} branches={branches} onBranch={onBranch} indexed={indexed} visit={visit}/>
       <Tabs.List className="atlas-tabs" aria-label="仓库视图">
         {tabs.map(([id,title,Icon])=><Tabs.Trigger key={id} value={id} asChild>
           <Button variant="ghost" size="sm"><Icon/>{title}</Button>
         </Tabs.Trigger>)}
       </Tabs.List>
       <div className="atlas-actions">{actions}</div>
     </div>
     <div className="atlas-body">
       <Tabs.Content value="code" className="atlas-code" forceMount hidden={tab!=='code'} style={tab!=='code'?{display:'none'}:undefined}>{children}</Tabs.Content>
       <Tabs.Content value="architecture"><LiveArchitecture key={JSON.stringify([pin.name,pin.branch,pin.commit,pin.url,pin.workspace,pin.repository])}
         pin={pin} files={files} visit={visit}/></Tabs.Content>
       <Tabs.Content value="calls">{detail.symbol?<><Button variant="ghost" size="sm" onClick={()=>window.dispatchEvent(new Event('triai:atlas-show-outline'))}><ArrowLeft/>全部符号</Button><AtlasCalls key={JSON.stringify([pin.commit,detail.symbol,detail.site])} {...detail} pin={pin} visit={visit}/></>:outline.items.length?<div className="atlas-picker">
         <Input placeholder="查找符号" aria-label="查找符号" value={query} onChange={e=>setQuery(e.target.value)}/>
         <div style={{display:'grid',maxHeight:'48vh',overflow:'auto',marginTop:12}}>
          {results.map(row=><Button variant="ghost" size="sm" key={row.line+':'+row.column} style={{justifyContent:'start'}} onClick={()=>window.dispatchEvent(new CustomEvent('triai:atlas-visit',{detail:{path:outline.path,...row}}))}>{row.symbol}<small>{row.kind} · L{row.line}</small></Button>)}
          {!results.length&&<p role="status">没有匹配的符号</p>}
         </div></div>:<Button variant="ghost" onClick={()=>setTab('code')}><ArrowLeft/>选择源文件</Button>}</Tabs.Content>
       <Tabs.Content value="runtime"><AtlasRuntime pin={pin} visit={visit}/></Tabs.Content>
       <Tabs.Content value="changes"><AtlasChanges pin={pin} visit={visit}/></Tabs.Content>
     </div>
   </Tabs.Root>
 </div>
}
