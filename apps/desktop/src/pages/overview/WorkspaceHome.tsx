import {OpenArchitecture} from '../architecture/OpenArchitecture'
import {useEffect,useState,type ReactNode} from 'react'
import {Activity as Impact,ChevronRight,ClipboardCheck,FolderGit2,GitBranch,GitCompare,Layers} from 'lucide-react'
import {navigate,type Context} from '../../navigation/routes'
import {Button} from '@/preview/ui/button'
import {Select,SelectTrigger,SelectValue,SelectContent,SelectItem} from '@/preview/ui/select'
import LiquidGlassButton from '@/components/kokonutui/liquid-glass-button'
import EmptyState from '@/components/kokonutui/empty-state'
import type {NativeBridge} from '../../api/native'
import type {Management} from '../../api/repositoryManagement'
import type {SetupPicker} from '../../api/setup'
import type {SetupActivity} from '../repositories/Setup'
import {useActivityVisible} from '../settings/SettingsPage'
import {Overview,type ReadOverview} from './Overview'
import {useCatalog,type Counts,type Filter,type Row,labels,filters} from './useCatalog'
import {Stats,type Store} from './Stats'
import {Dots} from './Dots'
import './home-atlas.css'
import './dashboard.css'

type Props={
  draftRows?:Row[];onAdd?:()=>void
  inspectRepo?:(name:string,commit?:string,branch?:string)=>void
  children?:ReactNode;counts?:number[];scope?:Context
  release?:string;bridge?:NativeBridge;repositories?:readonly string[]
  overview?:ReadOverview;ruleVersion?:string
  activity?:string;openRepos:(id?:string)=>void;openAgents:()=>void;search?:()=>void
  management?:Management;picker?:SetupPicker;setup?:SetupActivity;stats?:boolean;store?:Store
  onCounts?:(counts:Counts)=>void;onFilter?:(filter:Filter)=>void
}
const empty:Row[]=[]
export function WorkspaceHome(props:Props){
  const {scope,children,counts,release,bridge,openRepos,overview,ruleVersion,onCounts,onFilter,stats,store}=props
  const showActivity=useActivityVisible()
  const catalog=useCatalog({...props,desktopStore:bridge?.desktopStore})
  const repos=props.draftRows??catalog?.rows??empty
  const [filter,select]=useState<Filter>('all')
  const ready=repos.filter(x=>x.s===0).length,running=repos.filter(x=>x.s===1).length,attention=repos.filter(x=>x.s===2).length
  const all=repos.length
  useEffect(()=>{if(catalog&&!catalog.failed)onCounts?.({all,ready,running,attention})},
    [onCounts,all,ready,running,attention,!!catalog,catalog?.failed])
  if(stats)return <Stats store={showActivity?store:undefined} release={release}>
    <div className="home-atlas">
      {scope&&<LiquidGlassButton className="home-version-menu" icon={Layers} label="版本工具" side="bottom" align="end" actions={[
        {id:'compare',label:'版本差异',icon:GitCompare},{id:'impact',label:'影响分析',icon:Impact},
        {id:'review',label:'审核',icon:ClipboardCheck},
      ]} onSelect={id=>navigate({page:id==='compare'?'compare':id==='impact'?'impact':'review',context:scope})}/>}
      {scope&&overview?<Overview context={scope} read={overview} ruleVersion={ruleVersion}/>:
        <dl className={counts?"home-counts":"home-counts repo-totals"}>{(counts?['快照','构建目标','变更基线']:labels.slice(1)).map((label,i)=>
          <div key={label}><dt>{label}</dt><dd>{(counts??[ready,running,attention])[i]}</dd></div>)}</dl>}
    </div>
  </Stats>
  const visible=repos.filter(x=>filter==='all'||filters[x.s+1]===filter).sort((a,b)=>b.s-a.s).slice(0,10)
  const detail=(row:Row)=>{
    if(props.inspectRepo){props.inspectRepo(row.name,row.rev||undefined,row.branch||undefined);return}
    if(!row.selection){openRepos(row.id);return}
    openRepos()
    requestAnimationFrame(()=>window.dispatchEvent(new CustomEvent('triai:catalog-search',{detail:row.name})))
  }
  if((catalog||props.draftRows)&&!all&&!children)return <div className="home-atlas dashboard">
    <div><OpenArchitecture/></div>
    {catalog?.failed?<Button onClick={()=>openRepos()}>查看仓库</Button>:
      <EmptyState title="暂无仓库" description="" onAdd={props.onAdd??(()=>openRepos())}/>}
  </div>
  return <div className="home-atlas dashboard">
    <div className="summaryGrid">
      <Dots repos={repos} detail={detail} view={value=>onFilter?onFilter(value):openRepos()}/>
      {showActivity&&children?children:<section className="live"><h2>Agent 实时查询</h2>
        <span className="home-muted">{showActivity?'等待 Agent 查询':'查询动态已关闭'}</span>
      </section>}
    </div>
    <section className="recent">
      <div className="head">
        <h1 style={{marginRight:'auto'}}>仓库动态</h1>
        <OpenArchitecture/>
        <Select value={filter} onValueChange={v=>select(v as Filter)}>
          <SelectTrigger aria-label="筛选仓库"><SelectValue/></SelectTrigger>
          <SelectContent>{filters.map((key,i)=><SelectItem key={key} value={key}>{labels[i]}</SelectItem>)}</SelectContent>
        </Select>
      </div>
      {visible.map((x,i)=><div className="repoLine" key={JSON.stringify([x.id,x.branch,i])}>
        <Button variant="link" onClick={()=>detail(x)}><FolderGit2/><bdi>{x.name}</bdi></Button>
        <span className="branch"><GitBranch/><bdi>{x.branch||'—'}</bdi></span>
        <span className="mono" title={x.rev}>{x.rev.slice(0,7)||'尚未发布'}</span>
        <span className={'badge s'+x.s}><i/>{x.reason||labels[x.s+1]}</span>
        <Button variant="ghost" size="icon" aria-label={'详情 '+x.name} onClick={()=>detail(x)}><ChevronRight/></Button>
      </div>)}
      {!visible.length&&catalog&&<small>{catalog.failed?'读取仓库失败':'暂无仓库'}</small>}
    </section>
  </div>
}
