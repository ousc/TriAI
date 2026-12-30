import {directoryKey,directoryFields} from '../../api/directoryScope'
import {AddRepos} from './AddRepos'
import {Dialog,DialogContent,DialogTitle} from '@/preview/ui/dialog'
import {Button as PreviewButton} from '@/preview/ui/button'
import {CatalogContext,PublishedCatalog,ScheduleUnavailable} from './PublishedCatalog'
import {registerSetup} from '../assistant/repositoryPort'
import type {ReactNode} from 'react'
import {ManifestButtons,rememberManifest,restoreManifest,type ManifestItem} from './RepositoryManifest'
import {SourceButton} from '../documents/Source'
import EmptyState from '@/components/kokonutui/empty-state'
import SmoothTab from '@/components/kokonutui/smooth-tab'
import AICodeRun from '@/components/kokonutui/ai-code-run'
import {useContext,useId,useLayoutEffect,useMemo,useRef,useState} from 'react'
import {BookOpen,LayoutGrid,Table2,FolderSearch,Check,ChevronDown,CircleCheck,Database,FolderGit2,GitBranch,GitCommitHorizontal,Link2,Plus,RefreshCw,Save,Search,X} from 'lucide-react'
import {fuzzyMatch} from '../../components/kokonutui/action-search-bar'
import {composing} from '../../navigation/keyboard'
import {buildProblem} from '../../api/setup'
import Loader from '../../components/kokonutui/loader'
import {Button} from '../../components/ui/Button'
import {Input,Switch} from '../../components/ui/Fields'
import type {SavedSetup,SetupPicker,SetupRepository} from '../../api/setup'
import {Notice} from '../../ui/Controls'
import {blankRow,checkRows,GitRows,type GitRow} from './GitRows'
import {RepositoryPages,pageStart,pageSize} from './RepositoryPages'
import './setup.css'

type Choice={repo:SetupRepository;role:string;busy:boolean;choice:number;choose?:(index:number)=>void}

function BranchSearch({repo,role,choice,choose,busy}:Required<Choice>){
  const id=useId()
  const [query,search]=useState<string|null>(null)
  const [active,setActive]=useState(0)
  const expanded=query!==null&&!busy
  const results=expanded?repo.branches.flatMap(({name},index)=>{
    const match=fuzzyMatch(name,query??'')
    return match?[{index,name,score:match.score}]:[]
  }).sort((a,b)=>b.score-a.score):[]
  const selected=results[active]
  function open(){
    search('')
    setActive(Math.max(0,choice))
  }
  function apply(index:number){
    if(!busy)choose(index)
    search(null)
  }
  useLayoutEffect(()=>{
    if(busy)search(null)
    if(expanded)document.getElementById(id+'-'+active)?.scrollIntoView?.({block:'nearest'})
  },[active,expanded,busy,id,query])
  return <div className="setup-branch">
    <label>
      {expanded?<Search aria-hidden="true"/>:<GitBranch aria-hidden="true"/>}
      <Input role="combobox" aria-label={role+'分支'} aria-expanded={expanded} aria-autocomplete="list"
        aria-controls={expanded?id:undefined} aria-activedescendant={selected?id+'-'+active:undefined}
        className="field" disabled={busy} spellCheck={false} autoComplete="off" placeholder="搜索分支"
        value={query??repo.branches[choice]?.name??''} onBlur={()=>search(null)}
        onFocus={e=>e.currentTarget.select()} onClick={()=>{if(!expanded)open()}}
        onChange={e=>{search(e.currentTarget.value);setActive(0)}}
        onKeyDown={e=>{
          if(composing(e.nativeEvent)||e.metaKey||e.altKey||e.ctrlKey||e.shiftKey)return
          if(e.key==='Escape'&&expanded)search(null)
          else if(e.key==='Enter'){
            if(!expanded)open()
            else if(selected)apply(selected.index)
          }else if(e.key==='ArrowDown'||e.key==='ArrowUp'){
            if(!expanded)open()
            else if(results.length)setActive((active+(e.key==='ArrowDown'?1:-1)+results.length)%results.length)
          }else return
          e.preventDefault()
        }}/>
      <ChevronDown aria-hidden="true"/>
    </label>
    {expanded&&<div className="setup-options" id={id} role="listbox" aria-label={role+'分支'}>
      {results.map(({name,index},i)=><div role="option" aria-selected={active===i} id={id+'-'+i} key={name}
        onMouseDown={e=>e.preventDefault()} onClick={()=>apply(index)}
        onPointerMove={e=>{if(e.pointerType==='mouse')setActive(i)}}>
        <GitBranch aria-hidden="true"/><bdi>{name}</bdi>{choice===index&&<Check aria-label="当前分支"/>}
      </div>)}
      {!results.length&&<div role="status">没有匹配的分支</div>}
    </div>}
  </div>
}

function RepositoryChoice({repo,role,busy,choice,choose}:Choice){
  const branch=repo.branches[choice]
  return <div className="setup-repo" role="group" aria-label={role}>
    <div className="setup-name">
      <FolderGit2 aria-hidden="true"/>
      <small>{role}</small>
      <bdi>{repo.name}</bdi>
    </div>
    {branch?<>{choose?<BranchSearch repo={repo} role={role} busy={busy} choice={choice} choose={choose}/>:
      <div className="setup-ref"><GitBranch aria-hidden="true"/><bdi>{branch.name}</bdi></div>}
    <div className="setup-commit" aria-live="polite">
      <GitCommitHorizontal aria-hidden="true"/>
      <code>{branch.commit}</code><SourceButton key={branch.commit} name={repo.name} branch={branch.name} commit={branch.commit}/>
    </div></>:choose&&repo.branches.length?<><BranchSearch repo={repo} role={role} busy={busy} choice={choice} choose={choose}/>
      <Notice tone="error">未找到指定分支，请重新选择</Notice></>:<Notice>暂无本地分支</Notice>}
  </div>
}

function problem(error:unknown){
  switch(error instanceof Error?error.message:''){
    case 'BAD_REPOSITORY':return '不是可用的 Git 仓库'
    case 'NO_REPOSITORIES':return '未在直接子目录中找到 Git 仓库'
    case 'DUPLICATE':return '仓库已添加'
    case 'LIMIT':return '仓库数据或分支数量超出可处理范围'
    case 'BUSY':return '请先完成上一次目录选择'
    case 'STORAGE_UNAVAILABLE':return '无法保存仓库副本，请在设置中检查存储位置'
    case 'INSIDE_REPOSITORY':
    case 'STORE_INSIDE_REPOSITORY':return '请把仓库存储位置设在源码目录之外'
    case 'STALE':return '仓库已变化，请重新选择分支'
    case 'FORBIDDEN':return '请允许 TriAI 读取所选目录'
    default:return '读不到仓库，请检查目录和访问权限'
  }
}

type Operation='scan'|'pick'|'import'|'clear'|'save'|'restore'|'build'|'open'
const repositoryRole=(i:number)=>i===0?'主仓库':i===1?'依赖仓库':'依赖仓库 '+i

function SetupSteps({stage,finish}:{stage:number;finish:'index'|'open'|'save'|undefined}){
  const steps=[
    {icon:FolderGit2,label:'选择仓库'},
    {icon:GitBranch,label:'确认分支'},
  ]
  if(finish)steps.push(finish==='index'?{icon:Database,label:'生成索引'}:
    finish==='open'?{icon:BookOpen,label:'进入知识库'}:{icon:Save,label:'保存配置'})
  return <ol className="setup-steps" aria-label="配置步骤">
    {steps.map(({icon:Icon,label},index)=><li key={label}
      aria-current={index===stage?'step':undefined} data-done={index<stage||undefined}>
      <span>{index<stage?<CircleCheck aria-hidden="true"/>:<Icon aria-hidden="true"/>}{label}</span>
    </li>)}
  </ol>
}

export type SetupActivity={tasks?:{active:number;failed:number;cancelled:number;completed:number;total:number};text:string;running:boolean;detail?:ReactNode;done?:boolean;error?:boolean}
type Props={addRequest?:number;picker:SetupPicker;extension?:boolean;reveal?:()=>void;onActivity?:(activity:SetupActivity)=>void}
export function Setup({picker,onActivity,extension,reveal,addRequest}:Props){
  if(picker.issue)return <Notice tone="error">{picker.issue==='installation'?
    '安装文件校验失败，请重新安装 TriAI':'仓库配置与知识库不匹配，请核对原配置'}</Notice>
  return <RepositorySetup key={picker.publishedOnly?'published':'setup'} picker={picker} addRequest={addRequest} onActivity={onActivity} extension={extension} reveal={reveal}/>
}

function RepositorySetup({picker,onActivity,extension,reveal,addRequest}:Props){
  const desktop=addRequest!==undefined
  const catalog=useContext(CatalogContext)
  const [dialog,setDialog]=useState(false)
  const lastRequest=useRef(0)
  const [commitImported,confirmImport]=useState(false)
  const [layout,setLayout]=useState('table')
  const empty=useRef<HTMLDivElement>(null)
  const [repos,setRepos]=useState<SetupRepository[]>([])
  const [remote,setRemote]=useState<GitRow[]|null>(null)
  const [page,showPage]=useState(0)
  const [filter,search]=useState('')
  const checked=useMemo(()=>checkRows(remote??[]),[remote])
  const {grouped,errors}=checked
  const urls=[...grouped.keys()]
  const [directories,setDirectories]=useState(new Map<string,string[]>())
  const onDirectories=(key:string,dirs:string[])=>setDirectories(old=>new Map(old).set(key,dirs))
  const [sources,sourceRows]=useState<ManifestItem[]>([])
  const [unbound,locate]=useState<ManifestItem[]>([])
  function loadManifest(items:ManifestItem[]){
    if(pending.current)return
    setDirectories(old=>{
      const next=new Map(old)
      for(const item of items)if(item.includeDirs)next.set(directoryKey(item.name,item.url),item.includeDirs)
      return next
    })
    const addresses=items.flatMap(({url,branches})=>url?branches.map(branch=>({url,branch})):[])
    if(addresses.length&&!picker.importGit){setFailure('当前连接无法导入远程仓库');return}
    setFailure('')
    if(desktop){
      const pairs=new Set((remote??[]).map(row=>JSON.stringify([row.url.trim(),row.branch.trim()])))
      const fresh=addresses.filter(row=>!pairs.has(JSON.stringify([row.url,row.branch])))
      if(fresh.length)setRemote([...(remote??[]),...fresh])
      locate([...unbound,...items.filter(item=>!item.url)])
      setDialog(true)
    }else{
      locate(items.filter(item=>!item.url))
      if(addresses.length)setRemote(addresses)
    }
  }
  const remoteButton=useRef<HTMLButtonElement>(null)
  const [choices,setChoices]=useState<number[]>([])
  const [saved,setSaved]=useState<SavedSetup & {restored:boolean}>()
  const portableRows=useMemo(()=>saved?
    (!saved.restored&&sources.length===saved.repositories.length?sources:restoreManifest(saved)):repos.map((repo,i)=>{
    const primary=repo.branches[choices[i]]?.name
    const source=sources[i]
    return {...directoryFields(directories.get(directoryKey(repo.name,source?.url))??source?.includeDirs),name:repo.name,url:source?.url??null,branches:primary?
      [...new Set([primary,...(source?.branches??[])])]:[]}
  }),[saved,repos,choices,sources,directories])
  const extra=portableRows.reduce((total,row)=>total+Math.max(0,row.branches.length-1),0)
  const [failedBuild,setFailedBuild]=useState(false)
  const [built,setBuilt]=useState<{files:number;spans:number}>()
  const [apiSlot,setApiSlot]=useState(false)
  const [readFailed,setReadFailed]=useState<boolean|'reopen'>(false)
  const [busy,setBusy]=useState<Operation|undefined>(picker.publishedOnly?'restore':undefined)
  const persistent=!!picker.save&&!!picker.saved
  const saveOnly=persistent&&!picker.build&&!picker.open
  const [failure,setFailure]=useState('')
  const [revoked,setRevoked]=useState(false)
  const [resetRequired,setResetRequired]=useState(false)
  // Saved rows restore a summary. Only a picker save in this document
  // carries fresh directory grants for the installed builder.
  const reselect=!!(saved?.restored&&picker.requiresFreshSelection&&picker.build&&!picker.open)
  const autoOpen=useRef(false)
  const [waiting,setWaiting]=useState(false)
  const [connecting,setConnecting]=useState(false)
  useLayoutEffect(()=>{
    setWaiting(false)
    if(!onActivity||connecting||(busy!=='open'&&busy!=='restore'))return
    // A slow native request still owns the session. Don't submit a second open.
    const timer=window.setTimeout(()=>setWaiting(true),10_000)
    return ()=>window.clearTimeout(timer)
  },[busy,picker,connecting,onActivity])
  const afterSave=useRef(false)
  const automatic=!!(extension||onActivity)&&!!picker.build
  const reselectHint=useId()
  const failureId=useId()
  const showReselect=reselect&&!busy&&!failure
  // Both the first publication and later opens depend on the saved receipt.
  // Keep it through failed opens and stale-profile checks.
  const preserveSelection=!!((built&&(picker.requiresFreshSelection||picker.managedBuild))||(picker.open&&saved))
  const canBuild=!!(saved&&picker.build&&!picker.open&&!built&&!resetRequired&&!reselect)
  const canBindApi=canBuild&&saved?.restored===false&&saved.repositories.length===2&&typeof picker.buildApi==='function'
  const pending=useRef<symbol|null>(null)
  const handoffTimer=useRef<number|undefined>(undefined)
  const rows=useRef<HTMLDivElement>(null)
  const focusChoice=useRef<number|null>(null)
  const add=useRef<HTMLButtonElement>(null)
  const receipt=useRef<HTMLSpanElement>(null)
  const buildResult=useRef<HTMLDivElement>(null)
  const actionButton=useRef<HTMLButtonElement>(null)
  const focusRetry=useRef(false)
  const focusAfterSave=useRef(false)
  const focusAfterClear=useRef(false)
  useLayoutEffect(()=>{
    autoOpen.current=false
    afterSave.current=false
    setConnecting(false)
    setDialog(false);confirmImport(false)
    locate([]);sourceRows([]);setDirectories(new Map())
    setRepos([])
    showPage(0);search('')
    setRemote(null)
    setChoices([])
    setSaved(undefined)
    setBuilt(undefined)
    setApiSlot(false)
    setReadFailed(false)
    setBusy(undefined)
    setFailure('')
    setRevoked(false)
    setResetRequired(false)
    if(persistent||picker.publishedOnly)void run('restore')
    const retire=()=>{
      window.clearTimeout(handoffTimer.current)
      pending.current=null
      setRepos([])
      setRemote(null)
      setSaved(undefined)
      setBuilt(undefined)
      setApiSlot(false)
      setBusy(undefined)
      setRevoked(true)
    }
    window.addEventListener('pagehide',retire)
    return ()=>{
      window.removeEventListener('pagehide',retire)
      window.clearTimeout(handoffTimer.current)
      pending.current=null
      focusAfterClear.current=false
      focusAfterSave.current=false
      focusRetry.current=false
      focusChoice.current=null
    }
  },[picker])
  useLayoutEffect(()=>{
    if(!busy&&focusChoice.current!==null){
      const index=focusChoice.current
      focusChoice.current=null
      if(document.activeElement===document.body)
        rows.current?.querySelectorAll<HTMLInputElement>('[role=combobox]')[index]?.focus()
    }
    if(!busy&&focusAfterSave.current){
      focusAfterSave.current=false
      if(document.activeElement===document.body)receipt.current?.focus()
    }
    if(!busy&&focusAfterClear.current){
      focusAfterClear.current=false
      if(document.activeElement===document.body)(add.current??empty.current?.querySelector('button'))?.focus()
    }
  },[busy,repos,saved])
  const editingRemote=remote!==null&&!desktop
  useLayoutEffect(()=>{
    if(!addRequest||addRequest===lastRequest.current||busy==='restore')return
    lastRequest.current=addRequest
    if(!picker.publishedOnly)setDialog(true)
  },[addRequest,busy,picker])
  useLayoutEffect(()=>{
    if(!commitImported||busy)return
    confirmImport(false)
    if(!saved&&!unbound.length&&repos.length&&repos.every((r,i)=>r.branches[choices[i]])){
      void run('save')
    }else setDialog(true)
  },[commitImported,busy,repos,choices,saved,unbound])

  useLayoutEffect(()=>{
    if(document.activeElement===document.body){
      if(built)buildResult.current?.focus()
      else if(focusRetry.current)actionButton.current?.focus()
    }
    focusRetry.current=false
  },[built,failure])

  useLayoutEffect(()=>{
    if(!onActivity)return
    const running=!revoked&&(busy==='open'||busy==='build'||busy==='import'||busy==='save'||busy==='restore'&&!extension)
    const text=failure|| (revoked?'授权已撤销':busy==='build'?(saved?.repositories.length===1?saved.repositories[0].name+' · 构建索引':'构建索引 · '+saved?.repositories.length+' 个仓库'):busy==='save'?'保存仓库副本':busy==='import'?'正在拉取仓库':
      busy==='open'?(connecting?'正在连接查询服务':waiting?'等待知识库服务响应':'正在打开知识库'):
      busy==='restore'&&!extension?(waiting?'等待仓库配置响应':'正在读取仓库配置'):built?(extension?'索引已生成，重启生效':'索引已就绪'):
      saved? (picker.open?'打开知识库':reselect?'需要重新授权':''):repos.length?'待确认仓库':'')
    const status=busy==='build'?'running':built?'done':failedBuild&&failure?'error':null
    const detail=saved&&status?<><h2>索引活动</h2><AICodeRun repositories={saved.repositories} status={status}>
      {failure&&<Notice tone="error">{failure}</Notice>}
      {built&&<span>{built.files} 个文件 · {built.spans} 个片段</span>}
      {status==='error'&&canBuild&&!busy&&!revoked&&<Button type="button" onClick={()=>void run('build')}>
        <RefreshCw/>重试</Button>}
    </AICodeRun></>:text?<><h2>工作区</h2><p role="status">{text}</p>
      {readFailed===true&&!busy&&!revoked&&
        <Button type="button" onClick={()=>void run('restore',true)}><RefreshCw/>重新读取</Button>}
      {failure&&!busy&&saved?.restored&&picker.open&&!resetRequired&&!readFailed&&!revoked&&
        <Button type="button" onClick={()=>void run('open')}><RefreshCw/>重试</Button>}
    </>:undefined
    onActivity({text,running,detail,error:!!failure||revoked,done:!!built})
  },[onActivity,busy,revoked,failure,built,saved,reselect,picker,repos.length,canBuild,failedBuild,apiSlot,extension,resetRequired,readFailed,waiting,connecting])
  useLayoutEffect(()=>{
    if((!extension&&!onActivity)||busy||failure||revoked||resetRequired||!saved)return
    if(saved.restored&&picker.open&&!picker.build&&!autoOpen.current){
      autoOpen.current=true
      void run('open')
    }else if(saved.restored&&picker.managedBuild&&canBuild&&!autoOpen.current){
      autoOpen.current=true
      void run('build')
    }else if(afterSave.current&&canBuild){
      afterSave.current=false
      void run('build')
    }
  },[extension,onActivity,busy,failure,revoked,resetRequired,saved,picker,canBuild])

  function display(record:SavedSetup,restored:boolean){
    setRemote(null)
    setSaved({...record,restored})
    if(restored)setApiSlot(false)
    setBuilt(undefined)
    setResetRequired(false)
    setRepos([])
    setChoices([])
  }
  useLayoutEffect(()=>registerSetup(picker,{
    snapshot:()=>({
      busy:!!pending.current||!!busy,
      blocked:!!(revoked||readFailed||resetRequired||picker.publishedOnly),
      draft:!!(repos.length||remote||unbound.length),saved,rows:repos,portable:portableRows,
    }),
    scan:()=>run('scan'),
    importRows:loadManifest,
    async retry(){
      if(!saved||busy||revoked||resetRequired||readFailed)return {error:'UNAVAILABLE'}
      if(reselect)return {error:'RESELECT_REQUIRED'}
      if(built)return {error:'ALREADY_BUILT'}
      if(saved.restored&&picker.open&&!picker.build)return run('open')
      if(canBuild)return run('build')
      return {error:'UNAVAILABLE'}
    },
    stage(selected,sources){
      setRepos(selected)
      sourceRows(sources)
      setChoices(selected.map(()=>-1))
      setFailure('')
    },
    saved(record,sources){
      afterSave.current=false
      sourceRows(sources)
      display(record,false)
      setFailure('')
      setBusy('build')
    },
    finish(result,error){
      setBusy(undefined)
      if(result){setBuilt(result);setFailedBuild(false);setFailure('')}
      else{
        setFailedBuild(true)
        setResetRequired(error instanceof Error&&error.message==='STALE')
        setFailure(buildProblem(error))
      }
    },
    reveal:()=>{
      if(desktop)setDialog(true)
      else if(reveal)reveal()
      else window.dispatchEvent(new CustomEvent('triai:startup-page',{detail:'repositories'}))
    },
  }))

  async function run(action:Operation,recheck=false,bindLocal=false){
    if(pending.current||revoked)return
    if(picker.publishedOnly&&action!=='restore')return
    if(action==='clear'&&preserveSelection)return
    if((action==='pick'||action==='scan'||action==='import')&&(saved||resetRequired))return
    if(action==='import'&&(!picker.importGit||!urls.length||errors.some(Boolean)))return
    if(editingRemote&&(action==='save'||action==='pick'||action==='scan'))return
    if(action==='save'&&(unbound.length||saved||resetRequired||!repos.length||repos.some((r,i)=>!r.branches[choices[i]])))return
    if(action==='build'&&!canBuild)return
    if(action==='open'&&(!saved?.restored||resetRequired||!picker.open||picker.build))return
    const ticket=Symbol()
    let handingOff=false
    pending.current=ticket
    if(action!=='build'&&action!=='save')setApiSlot(false)
    setFailedBuild(false)
    setBusy(action)
    setFailure('')
    try{
      // Preserve the original click for the native dialog.
      if(action==='restore'){
        await Promise.resolve()
        if(pending.current!==ticket||!picker.saved)return
        const record=await picker.saved()
        if(pending.current!==ticket)return
        setReadFailed(false)
        if(record)display(record,true)
        else if(recheck&&saved){
          setSaved(undefined)
          setBuilt(undefined)
          setResetRequired(false)
        }
        else if(recheck&&resetRequired)setFailure('清空后重选仓库')
      }else if(action==='pick'||action==='scan'||action==='import'){
        let selected:SetupRepository[]|null
        if(action==='import'){
          if(!picker.importGit)return
          selected=await picker.importGit(urls)
        }else if(action==='scan'){
          if(!picker.scan)return
          selected=await picker.scan()
        }else if(!bindLocal&&picker.pickMany)selected=await picker.pickMany()
        else{
          const repo=await picker.pick()
          selected=repo?[repo]:null
        }
        if(pending.current===ticket&&selected){
          if(!selected.length||
            (action==='import'&&selected.length!==urls.length))throw new Error('BAD_FRAME')
          showPage(pageStart(repos.length));search('')
          focusChoice.current=repos.length%pageSize
          if(!desktop||action==='import')setRemote(null)
          setRepos([...repos,...selected])
          const remaining=[...unbound]
          const incoming=selected.map((repo,i)=>{
            const url=action==='import'?urls[i]:null
            const at=url?-1:bindLocal?0:remaining.findIndex(row=>row.name===repo.name)
            const branches=url?[...(grouped.get(url)??[])]:at>=0?remaining.splice(at,1)[0].branches:
              repo.branches.map(item=>item.name)
            return {name:repo.name,url,branches:branches.map(name=>name||repo.branches[0]?.name).filter(Boolean)}
          })
          sourceRows([...sources,...incoming])
          locate(remaining)
          const indices=selected.map((repo,i)=>{
            const branch=incoming[i].branches[0]
            return branch?repo.branches.findIndex(item=>item.name===branch):0
          })
          setChoices([...choices,...indices])
          if(desktop&&action==='import')confirmImport(true)
          if(action==='scan')return {staged:selected.length,confirmationRequired:true}
        }
        if(action==='scan')return {error:'CANCELLED'}
        if(desktop&&action==='import'&&!selected)setDialog(true)
      }else if(action==='save'){
        if(!picker.save||!picker.saved)return
        const selections=repos.map((repo,i)=>{
          const {name:branch,commit}=repo.branches[choices[i]]
          return {branch,commit,...directoryFields(portableRows[i].includeDirs)}
        })
        const record=await picker.save(selections)
        if(pending.current!==ticket)return
        if(record.repositories.length!==repos.length||record.repositories.some((entry,i)=>
          entry.name!==repos[i].name||entry.branch!==selections[i].branch||entry.commit!==selections[i].commit
        ))throw new Error('BAD_FRAME')
        sourceRows(portableRows)
        rememberManifest(record,portableRows,extension)
        focusAfterSave.current=true
        setDialog(false)
        afterSave.current=automatic
        display(record,false)
      }else if(action==='open'){
        if(!picker.open)return
        await picker.open()
        if(pending.current!==ticket)return
        // A successful open retires the setup bridge. Only DesktopApp can
        // validate the new reader and unmount this screen, even if it is late.
        handingOff=true
        setConnecting(true)
        handoffTimer.current=window.setTimeout(()=>{
          if(pending.current!==ticket)return
          setBusy(undefined)
          setReadFailed('reopen')
          setFailure('知识库连接超时，请重启 TriAI')
        },10_000)
        return {opening:true}
      }else if(action==='build'){
        if(!picker.build)return
        // A requested binding must never fall back to an unbound build.
        const build=apiSlot?(canBindApi?picker.buildApi:undefined):picker.build
        if(!build)throw new Error('STALE')
        const {files,spans}=await build.call(picker)
        if(pending.current!==ticket)return
        if(!Number.isSafeInteger(files)||files<0||!Number.isSafeInteger(spans)||spans<0)
          throw new Error('BAD_FRAME')
        setBuilt({files,spans})
        setApiSlot(false)
        return {files,spans,restartRequired:!!extension}
      }else{
        await picker.clear()
        if(pending.current!==ticket)return
        locate([]);sourceRows([]);setDirectories(new Map())
        focusAfterClear.current=true
        setRemote(null)
        setRepos([])
        showPage(0);search('')
        setChoices([])
        setSaved(undefined)
        setBuilt(undefined)
        setResetRequired(false)
      }
    }catch(error){
      if(pending.current!==ticket)return
      if(desktop&&action==='import')setDialog(true)
      if(error instanceof Error&&error.message==='FORBIDDEN'){
        setRemote(null)
        setRepos([])
        setSaved(undefined)
        setBuilt(undefined)
        setApiSlot(false)
        setRevoked(true)
        return
      }
      if(action==='build'||action==='open'){
        if(error instanceof Error&&error.message==='REOPEN_REQUIRED'){
          // The host has retired this setup session. Keep its ticket locked
          // until the window closes or a different picker takes over.
          handingOff=true
          setBusy(undefined)
          setApiSlot(false)
          setReadFailed('reopen')
          setFailure('请退出并重新打开 TriAI')
          return
        }
        if(action==='build'&&saved?.restored&&picker.managedBuild&&error instanceof Error&&error.message==='NO_GRANT'){
          setResetRequired(true)
          setFailure('找不到原来的仓库副本，请重新添加仓库')
          return {error:'NO_GRANT'}
        }
        const stale=error instanceof Error&&error.message==='STALE'
        if(stale)setApiSlot(false)
        focusRetry.current=!stale
        setResetRequired(stale)
        setFailedBuild(action==='build')
        const reason=error instanceof Error?error.message:''
        const openFailure=reason==='BUSY'?'知识库服务正忙':reason==='UNAVAILABLE'?'知识库连接失败，请稍后重试':
          reason==='BAD_FRAME'?'没有收到完整的查询结果，请重新连接':'没能打开知识库，请重试'
        setFailure(stale?'仓库配置已变化':action==='open'?openFailure:buildProblem(error))
        return {error:stale?'STALE':action==='open'?'OPEN_FAILED':'BUILD_FAILED'}
      }
      if(action==='restore'){
        // A second window saved while this window still holds a draft.
        // Reading again cannot replace that draft in this session.
        if(saveOnly&&recheck&&error instanceof Error&&error.message==='STALE'){
          setReadFailed('reopen')
          setFailure('配置已变更，请重新打开窗口')
          return
        }
        setReadFailed(true)
        setFailure('无法读取已保存的仓库')
        return
      }
      if(action==='save'||((action==='pick'||action==='scan'||action==='import')&&persistent&&error instanceof Error&&error.message==='STALE')){
        setRemote(null)
        if(error instanceof Error&&error.message==='BAD_REPOSITORY'){
          setFailure('仓库或分支已变化，清空后重选')
          setResetRequired(true)
          return
        }
        const stale=error instanceof Error&&error.message==='STALE'
        if(stale)setResetRequired(true)
        setFailure(stale?'仓库配置已变化':'未能确认保存结果')
        setReadFailed(true)
        return
      }
      setFailure(action==='clear'?'清空失败':problem(error))
      // A malformed or missing reply may follow a successful native change.
      // Reconcile both sides before a further pick can occupy the wrong slot.
      if(action==='clear'||!(error instanceof Error)||
          !['BAD_REPOSITORY','NO_REPOSITORIES','DUPLICATE','BUSY','LIMIT'].includes(error.message)){
        setRemote(null)
        setResetRequired(true)
      }
    }finally{
      if(!handingOff&&pending.current===ticket){pending.current=null;setBusy(undefined)}
    }
  }
  const visible=useMemo(()=>saved?saved.repositories.map(({name,branch,commit})=>({
    name,branches:[{name:branch,commit}],
  })):repos,[saved,repos])
  const filtered=useMemo(()=>{
    const needle=filter.trim().toLocaleLowerCase()
    return visible.flatMap((repo,index)=>!needle||repo.name.toLocaleLowerCase().includes(needle)?[{repo,index}]:[])
  },[visible,filter])
  const start=Math.min(page,pageStart(filtered.length-1))
  const unresolved=repos.findIndex((repo,i)=>!repo.branches[choices[i]])
  useLayoutEffect(()=>{if(rows.current)rows.current.scrollTop=0},[start,filter,layout])
  const mainBranch=repos[0]?.branches[choices[0]]?.name
  const matches=useMemo(()=>mainBranch?repos.map(repo=>repo.branches.findIndex(branch=>branch.name===mainBranch)):[],
    [repos,mainBranch])
  const changes=matches.filter((index,i)=>index>=0&&index!==choices[i]).length
  const runStatus=busy==='build'?'running':built?'done':failedBuild&&failure?'error':null
  const finish=!persistent?undefined:picker.build&&!picker.open?'index':picker.open&&!picker.build?'open':'save'
  const stage=reselect||resetRequired||!visible.length?0:!saved?1:built||finish==='save'?3:2
  if(desktop&&dialog&&(saved||revoked||readFailed||resetRequired||busy==='build'||busy==='open'||busy==='save'||busy==='import')){
    const close=()=>setDialog(false)
    return <Dialog open onOpenChange={open=>{if(!open)close()}}>
      <DialogContent className="repo-import sm:max-w-md p-6" aria-describedby={undefined}>
        <DialogTitle>添加仓库</DialogTitle>
        <p role="status">{revoked?'仓库访问权限已失效':failure||(built?'重启后可继续添加仓库':busy==='open'?'正在打开知识库':
          busy==='import'?'正在拉取仓库':busy==='build'?'正在构建索引':busy==='save'?'正在保存':'请先处理当前仓库配置')}</p>
        <div className="import-end">
          <PreviewButton variant="ghost" onClick={close}>关闭</PreviewButton>
          {!busy&&!revoked&&readFailed===true&&<PreviewButton onClick={()=>void run('restore',true)}>重新读取</PreviewButton>}
          {!busy&&!revoked&&canBuild&&<PreviewButton onClick={()=>{close();void run('build')}}>重试构建</PreviewButton>}
          {!busy&&!revoked&&!built&&!readFailed&&!preserveSelection&&(extension||resetRequired||reselect)&&
            <PreviewButton variant="outline" onClick={()=>void run('clear')}>清空待添加仓库</PreviewButton>}
        </div>
      </DialogContent>
    </Dialog>
  }
  if(revoked)return <Notice tone="error">仓库访问权限已失效</Notice>
  if(busy==='restore')return onActivity?null:<div className="setup-picker setup-actions">
    <Loader className="setup-loader" title="正在读取配置…" size="sm"/>
  </div>
  if(readFailed)return <div className="setup-actions">
    <Notice tone="error">{failure}</Notice>
    {readFailed!=='reopen'&&<Button type="button" onClick={()=>void run('restore',true)}><RefreshCw aria-hidden="true"/>重新读取</Button>}
  </div>
  if(desktop&&!picker.publishedOnly&&!resetRequired&&!saved&&persistent){
    const dismiss=()=>{
      if(pending.current)return
      setDialog(false)
      if(repos.length)void run('clear')
      else{setRemote(null);locate([]);setDirectories(new Map());setFailure('')}
    }
    const submit=()=>{
      if(pending.current)return
      setDialog(false)
      void run(urls.length?'import':'save')
    }
    return <>
      {dialog&&<AddRepos directories={directories} onDirectories={onDirectories} busy={!!busy} failure={failure} rows={remote??[]} selected={repos}
        choices={choices} sources={sources} locate={unbound} checked={checked}
        canImport={!!picker.importGit} build={!!picker.build} load={loadManifest}
        change={(draft,indices)=>{setChoices(indices);setRemote(draft.length?draft:null);setFailure('')}}
        pick={bind=>void run('pick',false,bind)}
        scan={picker.scan?()=>void run('scan'):undefined} skip={()=>locate(unbound.slice(1))}
        close={dismiss} submit={submit} warn={setFailure}/>}
      {!extension&&!dialog&&<ScheduleUnavailable/>}
      {!extension&&!dialog&&!busy&&<div ref={empty} className="setup-empty">
        <EmptyState title="暂无仓库" description="" onAdd={()=>setDialog(true)}/>
      </div>}
    </>
  }
  const choicesView=!!visible.length&&<>
    {visible.length>pageSize&&<div className="setup-batch">
      <Input value={filter} aria-label="筛选仓库" placeholder="搜索仓库" onChange={e=>{search(e.target.value);showPage(0)}}/>
      {unresolved>=0&&<Button type="button" onClick={()=>{search('');showPage(pageStart(unresolved))}}>定位未选分支</Button>}
      <RepositoryPages start={start} total={filtered.length} show={showPage}/>
    </div>}
    <SmoothTab label="仓库视图" className="setup-layout" value={layout}
    onValueChange={setLayout}
    items={[{id:'table',title:'表格',icon:Table2},{id:'cards',title:'卡片',icon:LayoutGrid}].map(item=>({
      ...item,content:item.id===layout?<div className="setup-choices" data-view={layout} ref={rows}>
        {layout==='table'&&<div className="setup-columns" aria-hidden="true">
          <span>仓库</span><span>分支</span><span>{picker.publishedOnly?'当前可查询':'选中提交'}</span>
        </div>}
        {!filtered.length&&<Notice>没有匹配的仓库</Notice>}
        {filtered.slice(start,start+pageSize).map(({repo,index:i})=><RepositoryChoice key={i} repo={repo}
          choice={choices[i]??0} choose={saved?undefined:index=>setChoices(old=>old.map((n,j)=>i===j?index:n))}
          role={repositoryRole(i)} busy={!!busy||resetRequired}/>)}
      </div>:undefined,
    }))}/></>
  if(picker.publishedOnly){
    if(!saved)return <Notice tone="error">未找到已发布知识库的仓库配置</Notice>
    if(desktop)return <PublishedCatalog saved={saved} rows={portableRows}/>
    return <div className="setup-picker" data-filled>
      <Notice>上次保存的配置 · 只读</Notice>
      {choicesView}
      <ManifestButtons rows={portableRows} disabled={!!busy}/>
    </div>
  }
  if(desktop&&saved&&!resetRequired&&!reselect&&onActivity){
    return <>
      {!extension&&<PublishedCatalog saved={saved} rows={portableRows} catalog={{...catalog,
        status:saved.repositories.map(()=>built?'ready':failure||!busy?'attention':'running')}}/>}
    </>
  }
  return <div className="setup-picker" data-filled={visible.length>0||undefined} aria-busy={!!busy}>
    {!!visible.length&&<SetupSteps stage={stage} finish={finish}/>}
    {!visible.length&&!resetRequired&&!editingRemote&&!unbound.length&&<div ref={empty} className="setup-empty" inert={!!busy}>
      <EmptyState title="暂无仓库" description="选择本地 Git 仓库" onAdd={()=>void run('pick')}/>
    </div>}
    {!saved&&!editingRemote&&unbound.length>0&&<div className="setup-batch">
      <Button type="button" disabled={!!busy||resetRequired} onClick={()=>void run('pick',false,true)}>
        <FolderGit2/>定位 <bdi>{unbound[0].name}</bdi></Button>
      <span>待定位 {unbound.length} 个仓库</span>
      <Button type="button" disabled={!!busy} onClick={()=>locate(unbound.slice(1))}><X/>跳过此仓库</Button>
    </div>}
    {extra>0&&<Notice>每仓索引选中分支，另 {extra} 个分支保留在清单中</Notice>}
    {!saved&&visible.length>1&&!editingRemote&&<div className="setup-batch">
      <strong>已选 {visible.length} 个仓库</strong>
      {!!changes&&<Button type="button" disabled={!!busy||resetRequired} onClick={()=>{
        if(!pending.current)setChoices(old=>old.map((index,i)=>matches[i]>=0?matches[i]:index))
      }}><GitBranch aria-hidden="true"/>将 {changes} 个仓库切换到 <bdi>{mainBranch}</bdi></Button>}
    </div>}
    {!onActivity&&saved&&runStatus?<AICodeRun repositories={saved.repositories} status={runStatus}>
      {failure&&<Notice tone="error" id={failureId}>{failure}</Notice>}
      {built&&<div className="setup-index" role="status" aria-atomic="true" tabIndex={-1} ref={buildResult}>
        <Database aria-hidden="true"/><strong>{extension?'索引已生成，重启生效':'索引已生成'}</strong>
        <span>{built.files} 个文件</span><span>{built.spans} 个片段</span>
      </div>}
    </AICodeRun>:choicesView}
    <div className="setup-actions">
      {saved&&!(onActivity&&busy)&&<span ref={receipt} className="setup-saved" role="status" tabIndex={-1}>
        <CircleCheck aria-hidden="true"/>{saveOnly?(saved.restored?'上次保存的配置':'配置已保存'):'已保存'}
      </span>}
      {saved?.restored&&picker.open&&!picker.build&&!resetRequired&&(busy==='open'?onActivity?null:
        <Loader className="setup-loader" title="正在打开知识库…" size="sm"/>:
        <Button type="button" ref={actionButton} disabled={!!busy}
          onClick={()=>void run('open')}><BookOpen aria-hidden="true"/>打开知识库</Button>)}
      {(canBindApi||(automatic&&repos.length===2&&!saved&&picker.buildApi))&&<label className="setup-api">
        <Link2 aria-hidden="true" size={16}/>
        <span>ArkTS · api → api.ets</span>
        <Switch checked={apiSlot} disabled={!!busy} aria-label="ArkTS · api → api.ets"
          aria-describedby={failure?failureId:undefined}
          onCheckedChange={value=>{
            if(pending.current)return
            setApiSlot(value)
            setFailure('')
          }}/>
      </label>}
      {canBuild&&(busy==='build'?onActivity?null:
        <div className="setup-progress" role="status"><Loader className="setup-loader" title="正在构建索引…" size="sm"/><i className="index-flow" role="progressbar" aria-label="构建索引"/></div>:
        <Button type="button" ref={actionButton} disabled={!!busy}
          aria-describedby={failure?failureId:undefined}
          onClick={()=>void run('build')}><Database aria-hidden="true"/>构建索引</Button>)}
      {saved&&(resetRequired||(picker.open&&!saved.restored))&&<Button type="button" disabled={!!busy} onClick={()=>void run('restore',true)}>
        <RefreshCw aria-hidden="true"/>重新读取
      </Button>}
      {!saved&&repos.length>0&&!resetRequired&&!editingRemote&&<Button type="button" ref={add}
        disabled={!!busy} onClick={()=>void run('pick')}>
        <Plus aria-hidden="true"/>添加依赖
      </Button>}
      {!editingRemote&&!resetRequired&&<ManifestButtons rows={portableRows} disabled={!!busy}
        load={!saved&&!unbound.length?loadManifest:undefined}/>}
      {picker.scan&&!saved&&!resetRequired&&!editingRemote&&<Button type="button" disabled={!!busy}
        onClick={()=>void run('scan')}><FolderSearch aria-hidden/>{busy==='scan'?'正在扫描…':'扫描父目录'}</Button>}
      {picker.importGit&&!saved&&!resetRequired&&<>
        <Button type="button" ref={remoteButton} aria-expanded={editingRemote} disabled={!!busy}
          onClick={()=>{setRemote(editingRemote?null:[blankRow()]);setFailure('')}}>
          {editingRemote?<X aria-hidden="true"/>:<Link2 aria-hidden="true"/>}
          {editingRemote?'取消':'远程 Git'}
        </Button>
        {remote&&<GitRows rows={remote} checked={checked} busy={!!busy}
          change={next=>{setRemote(next);setFailure('')}} warn={setFailure}
          cancel={()=>{setRemote(null);setFailure('');remoteButton.current?.focus()}}
          submit={()=>void run('import')}/>}
      </>}
      {persistent&&!saved&&!resetRequired&&!editingRemote&&repos.length>0&&<Button type="button"
        disabled={!!busy||!!unbound.length||repos.some((r,i)=>!r.branches[choices[i]])} onClick={()=>void run('save')}>
        <Save aria-hidden="true"/>{busy==='save'?'保存中…':automatic?'确认添加':'保存'}
      </Button>}
      {!preserveSelection&&(visible.length>0||resetRequired||unbound.length>0)&&<Button className="setup-clear" type="button"
        aria-describedby={showReselect?reselectHint:undefined}
        disabled={!!busy} onClick={()=>void run('clear')}>
        <X aria-hidden="true"/>清空
      </Button>}
    </div>
    {showReselect&&<Notice id={reselectHint}>请重新选择仓库</Notice>}
    {failure&&!(saved&&runStatus)&&!(onActivity&&saved?.restored&&picker.open)&&<Notice tone="error" id={failureId}>{failure}</Notice>}
  </div>
}
