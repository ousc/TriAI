import {useId,useLayoutEffect,useRef,useState} from 'react'
import {BookOpen,CircleCheck,Database,FolderGit2,GitBranch,GitCommitHorizontal,Link2,Plus,RefreshCw,Save,X} from 'lucide-react'
import Loader from '../../components/kokonutui/loader'
import type {SavedSetup,SetupPicker,SetupRepository} from '../../api/setup'
import {Notice} from '../../ui/Controls'
import './setup.css'

function RepositoryChoice({repo,role,busy,choice,choose}:{
  repo:SetupRepository;role:'主仓库'|'依赖仓库';busy:boolean;choice:number;choose?:(index:number)=>void
}){
  const branch=repo.branches[choice]
  return <div className="setup-repo" role="group" aria-label={role}>
    <div className="setup-name">
      <FolderGit2 aria-hidden="true"/>
      <small>{role}</small>
      <bdi>{repo.name}</bdi>
    </div>
    {branch?<>{choose?<label>
      <GitBranch aria-hidden="true"/>
      <select className="field" aria-label={role+'分支'} value={branch.name} disabled={busy}
        onChange={event=>choose(event.currentTarget.selectedIndex)}>
        {repo.branches.map(ref=><option key={ref.name} value={ref.name}>{ref.name}</option>)}
      </select>
    </label>:<div className="setup-ref"><GitBranch aria-hidden="true"/><bdi>{branch.name}</bdi></div>}
    <div className="setup-commit" aria-live="polite">
      <GitCommitHorizontal aria-hidden="true"/>
      <code>{branch.commit}</code>
    </div></>:<Notice>暂无本地分支</Notice>}
  </div>
}

function problem(error:unknown){
  switch(error instanceof Error?error.message:''){
    case 'BAD_REPOSITORY':return '不是可用的 Git 仓库'
    case 'DUPLICATE':return '仓库已添加'
    case 'BUSY':return '目录选择器正忙'
    default:return '无法读取仓库'
  }
}

type Operation='pick'|'clear'|'save'|'restore'|'build'|'open'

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

export function Setup({picker}:{picker:SetupPicker}){
  if(picker.issue)return <Notice tone="error">{picker.issue==='installation'?
    '安装文件校验失败，请重新安装 triAI':'仓库配置与知识库不匹配，请核对原配置'}</Notice>
  return <RepositorySetup key={picker.publishedOnly?'published':'setup'} picker={picker}/>
}

function RepositorySetup({picker}:{picker:SetupPicker}){
  const [repos,setRepos]=useState<SetupRepository[]>([])
  const [choices,setChoices]=useState<number[]>([])
  const [saved,setSaved]=useState<SavedSetup & {restored:boolean}>()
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
  const reselectHint=useId()
  const failureId=useId()
  const showReselect=reselect&&!busy&&!failure
  // Both the first publication and later opens depend on the saved receipt.
  // Keep it through failed opens and stale-profile checks.
  const preserveSelection=!!((built&&picker.requiresFreshSelection)||(picker.open&&saved))
  const canBuild=!!(saved&&picker.build&&!picker.open&&!built&&!resetRequired&&!reselect)
  const canBindApi=canBuild&&saved?.restored===false&&saved.repositories.length===2&&typeof picker.buildApi==='function'
  const pending=useRef<symbol|null>(null)
  const handoffTimer=useRef<number|undefined>(undefined)
  const rows=useRef<HTMLDivElement>(null)
  const focusChoice=useRef(false)
  const add=useRef<HTMLButtonElement>(null)
  const receipt=useRef<HTMLSpanElement>(null)
  const buildResult=useRef<HTMLDivElement>(null)
  const actionButton=useRef<HTMLButtonElement>(null)
  const focusRetry=useRef(false)
  const focusAfterSave=useRef(false)
  const focusAfterClear=useRef(false)
  useLayoutEffect(()=>{
    setRepos([])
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
      setSaved(undefined)
      setBuilt(undefined)
      setApiSlot(false)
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
      focusChoice.current=false
    }
  },[picker])
  useLayoutEffect(()=>{
    if(!busy&&focusChoice.current){
      focusChoice.current=false
      if(document.activeElement===document.body)
        rows.current?.querySelector<HTMLSelectElement>('.setup-repo:last-child select')?.focus()
    }
    if(!busy&&focusAfterSave.current){
      focusAfterSave.current=false
      if(document.activeElement===document.body)receipt.current?.focus()
    }
    if(!busy&&focusAfterClear.current){
      focusAfterClear.current=false
      if(document.activeElement===document.body)add.current?.focus()
    }
  },[busy,repos,saved])
  useLayoutEffect(()=>{
    if(document.activeElement===document.body){
      if(built)buildResult.current?.focus()
      else if(focusRetry.current)actionButton.current?.focus()
    }
    focusRetry.current=false
  },[built,failure])

  function display(record:SavedSetup,restored:boolean){
    setSaved({...record,restored})
    setApiSlot(false)
    setBuilt(undefined)
    setResetRequired(false)
    setRepos([])
    setChoices([])
  }
  async function run(action:Operation,recheck=false){
    if(pending.current||revoked)return
    if(picker.publishedOnly&&action!=='restore')return
    if(action==='clear'&&preserveSelection)return
    if(action==='pick'&&(saved||resetRequired||repos.length>=2))return
    if(action==='save'&&(saved||resetRequired||!repos.length))return
    if(action==='build'&&!canBuild)return
    if(action==='open'&&(!saved?.restored||resetRequired||!picker.open||picker.build))return
    const ticket=Symbol()
    let handingOff=false
    pending.current=ticket
    if(action!=='build')setApiSlot(false)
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
      }else if(action==='pick'){
        const selected=await picker.pick()
        if(pending.current===ticket&&selected){
          focusChoice.current=true
          setRepos(previous=>[...previous,selected])
          setChoices(previous=>[...previous,0])
        }
      }else if(action==='save'){
        if(!picker.save||!picker.saved)return
        const selections=repos.map((repo,i)=>{
          const {name:branch,commit}=repo.branches[choices[i]]
          return {branch,commit}
        })
        const record=await picker.save(selections)
        if(pending.current!==ticket)return
        if(record.repositories.length!==repos.length||record.repositories.some((entry,i)=>
          entry.name!==repos[i].name||entry.branch!==selections[i].branch||entry.commit!==selections[i].commit
        ))throw new Error('BAD_FRAME')
        focusAfterSave.current=true
        display(record,false)
      }else if(action==='open'){
        if(!picker.open)return
        await picker.open()
        if(pending.current!==ticket)return
        // A successful open retires the setup bridge. Only DesktopApp can
        // validate the new reader and unmount this screen, even if it is late.
        handingOff=true
        handoffTimer.current=window.setTimeout(()=>{
          if(pending.current!==ticket)return
          setBusy(undefined)
          setReadFailed('reopen')
          setFailure('知识库连接超时，请重启 triAI')
        },10_000)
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
      }else{
        await picker.clear()
        if(pending.current!==ticket)return
        focusAfterClear.current=true
        setRepos([])
        setChoices([])
        setSaved(undefined)
        setBuilt(undefined)
        setResetRequired(false)
      }
    }catch(error){
      if(pending.current!==ticket)return
      if(error instanceof Error&&error.message==='FORBIDDEN'){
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
          setFailure('请退出并重新打开 triAI')
          return
        }
        const stale=error instanceof Error&&error.message==='STALE'
        if(stale)setApiSlot(false)
        focusRetry.current=!stale
        setResetRequired(stale)
        setFailure(stale?'仓库配置已变化':action==='open'?'知识库打开失败':'索引构建失败')
        return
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
      if(action==='save'||(action==='pick'&&persistent&&error instanceof Error&&error.message==='STALE')){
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
          !['BAD_REPOSITORY','DUPLICATE','BUSY'].includes(error.message)){
        setResetRequired(true)
      }
    }finally{
      if(!handingOff&&pending.current===ticket){pending.current=null;setBusy(undefined)}
    }
  }
  if(revoked)return <Notice tone="error">仓库访问权限已失效</Notice>
  if(busy==='restore')return <div className="setup-picker setup-actions">
    <Loader className="setup-loader" title="正在读取配置…" size="sm"/>
  </div>
  if(readFailed)return <div className="setup-actions">
    <Notice tone="error">{failure}</Notice>
    {readFailed!=='reopen'&&<button type="button" onClick={()=>void run('restore',true)}><RefreshCw aria-hidden="true"/>重新读取</button>}
  </div>
  const visible=saved?saved.repositories.map(({name,branch,commit})=>({
    name,branches:[{name:branch,commit}],
  })):repos
  if(picker.publishedOnly){
    if(!saved)return <Notice tone="error">未找到已发布知识库的仓库配置</Notice>
    return <div className="setup-picker" data-filled>
      <Notice>上次保存的配置 · 只读</Notice>
      <div className="setup-choices">
        {visible.map((repo,i)=><RepositoryChoice key={i} repo={repo} choice={0}
          role={i===0?'主仓库':'依赖仓库'} busy={false}/>)}
      </div>
    </div>
  }
  const finish=!persistent?undefined:picker.build&&!picker.open?'index':picker.open&&!picker.build?'open':'save'
  const stage=reselect||resetRequired||!visible.length?0:!saved?1:built||finish==='save'?3:2
  const hint=failure||built||resetRequired||reselect?undefined:
    !visible.length?'选择本机 Git 仓库的根目录。':
    !saved&&visible.length===1?'选择分支，按需添加一个依赖仓库。':
    !saved?'分别选择主仓库和依赖仓库的分支。':
    canBindApi?'主仓库通过 api 导入依赖仓库的 api.ets 时，开启下方绑定。':
    canBuild?'按所选分支的提交生成本地索引。':
    picker.open&&!saved.restored?'重新读取配置，确认可用的知识库。':undefined
  return <div className="setup-picker" data-filled={visible.length>0||undefined} aria-busy={!!busy}>
    <SetupSteps stage={stage} finish={finish}/>
    {hint&&<p className="setup-hint">{hint}</p>}
    {!!visible.length&&<div className="setup-choices" ref={rows}>
      {visible.map((repo,i)=><RepositoryChoice key={i} repo={repo}
        choice={choices[i]??0} choose={saved?undefined:index=>setChoices(old=>old.map((n,j)=>i===j?index:n))}
        role={i===0?'主仓库':'依赖仓库'} busy={!!busy||resetRequired}/>)}
    </div>}
    <div className="setup-actions">
      {saved&&<span ref={receipt} className="setup-saved" role="status" tabIndex={-1}>
        <CircleCheck aria-hidden="true"/>{saveOnly?(saved.restored?'上次保存的配置':'配置已保存'):'已保存'}
      </span>}
      {saved?.restored&&picker.open&&!picker.build&&!resetRequired&&(busy==='open'?
        <Loader className="setup-loader" title="正在打开知识库…" size="sm"/>:
        <button type="button" className="primary" ref={actionButton} disabled={!!busy}
          onClick={()=>void run('open')}><BookOpen aria-hidden="true"/>打开知识库</button>)}
      {canBindApi&&<label className="setup-api">
        <Link2 aria-hidden="true" size={16}/>
        <span>ArkTS · api → api.ets</span>
        <input type="checkbox" role="switch" checked={apiSlot} disabled={!!busy}
          aria-describedby={failure?failureId:undefined}
          onChange={event=>{
            if(pending.current)return
            setApiSlot(event.currentTarget.checked)
            setFailure('')
          }}/>
      </label>}
      {canBuild&&(busy==='build'?
        <Loader className="setup-loader" title="正在构建索引…" size="sm"/>:
        <button type="button" className="primary" ref={actionButton} disabled={!!busy}
          aria-describedby={failure?failureId:undefined}
          onClick={()=>void run('build')}><Database aria-hidden="true"/>构建索引</button>)}
      {saved&&(resetRequired||(picker.open&&!saved.restored))&&<button type="button" disabled={!!busy} onClick={()=>void run('restore',true)}>
        <RefreshCw aria-hidden="true"/>重新读取
      </button>}
      {!saved&&repos.length<2&&!resetRequired&&<button type="button" className="primary" ref={add}
        disabled={!!busy} onClick={()=>void run('pick')}>
        <Plus aria-hidden="true"/>{repos.length?'添加依赖':'添加仓库'}
      </button>}
      {persistent&&!saved&&!resetRequired&&repos.length>0&&<button type="button" className="primary"
        disabled={!!busy} onClick={()=>void run('save')}>
        <Save aria-hidden="true"/>{busy==='save'?'保存中…':'保存'}
      </button>}
      {!preserveSelection&&(visible.length>0||resetRequired)&&<button className="setup-clear" type="button"
        aria-describedby={showReselect?reselectHint:undefined}
        disabled={!!busy} onClick={()=>void run('clear')}>
        <X aria-hidden="true"/>清空
      </button>}
    </div>
    {showReselect&&<Notice id={reselectHint}>请重新选择仓库</Notice>}
    {failure&&<Notice tone="error" id={failureId}>{failure}</Notice>}
    {built&&<div className="setup-index" role="status" aria-atomic="true" tabIndex={-1} ref={buildResult}>
      <Database aria-hidden="true"/><strong>索引已生成</strong>
      <span>{built.files} 个文件</span><span>{built.spans} 个片段</span>
    </div>}
  </div>
}
