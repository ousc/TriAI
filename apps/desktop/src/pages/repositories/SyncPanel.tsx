import {useEffect,useId,useLayoutEffect,useRef,useState,type ReactNode} from 'react'
import {ServiceError,type ErrorCode} from '../../api/contracts'
import {Notice} from '../../ui/Controls'
import {BrandScene} from '../../ui/brand'
import {Feedback} from '../../ui/feedback/Feedback'
import {Announcement} from '../../ui/accessibility/Reading'
import {navigate} from '../../navigation/routes'
import {checkStatus,failureLabels,validId,validTracking,type SyncCommand,type SyncHost,
  type SyncScope,type SyncStatus,type TrackedBranch,type Tracking} from './sync'
import './sync.css'

function time(seconds:string|null) {
  if(seconds===null) return '—'
  const date=new Date(Number(seconds)*1000)
  return Number.isFinite(date.getTime()) ? date.toLocaleString('zh-CN') : '时间不可用'
}

type Submit=(command:SyncCommand)=>void
function Policy({data,submit}:{data:SyncStatus;submit:Submit}) {
  const [interval,setIntervalText]=useState(String(data.interval_seconds))
  const valid=/^[1-9][0-9]{0,7}$/.test(interval)&&Number(interval)<=31536000
  const {enabled,paused,interval_seconds}=data
  const status='定时同步 · '+(!enabled?'已关闭':paused?'已暂停':'已启用')+' · '+interval_seconds+' 秒'
  const hint=useId()
  return <>
    <div className="aux-line" role="group" aria-label={status}>
      <span>{status}</span>
      <button data-policy="toggle" onClick={()=>submit({action:'configure',enabled:!enabled,paused:false,interval_seconds})}>
        {enabled?'关闭定时同步':'启用定时同步'}</button>
      {enabled && <button data-policy="pause" onClick={()=>submit({action:'configure',enabled,paused:!paused,interval_seconds})}>
        {paused?'恢复定时同步':'暂停定时同步'}</button>}
    </div>
    <form className="aux-line" data-sync-draft={interval!==String(interval_seconds)||undefined} onSubmit={e=>{e.preventDefault()
      if(valid) submit({action:'configure',enabled,paused,interval_seconds:Number(interval)})
    }}>
      <label>周期（秒）<input data-policy="period" aria-label="周期（秒）" inputMode="numeric" className="field" value={interval}
        aria-invalid={!valid} aria-describedby={valid?undefined:hint}
        onChange={e=>setIntervalText(e.target.value)}/></label>
      <button data-policy="apply" disabled={!valid||Number(interval)===interval_seconds}>应用周期</button>
      {!valid && <Notice id={hint} tone="error">1–31536000 秒，限整数</Notice>}
    </form>
  </>
}
function EditTracking({original,data,submit,close}:{
  original?:TrackedBranch;data:SyncStatus;submit:Submit;close:()=>void
}) {
  const [tracking,setTracking]=useState(original?.tracking??'')
  const [profile,setProfile]=useState(original?.profile??'')
  const [dependencies,setDependencies]=useState(original?.dependencies??'')
  const [pin,setPin]=useState(!!original&&'commit' in original.selection)
  const [value,setValue]=useState(!original?'':'branch' in original.selection?original.selection.branch:original.selection.commit)
  const draft:Tracking={tracking,profile,dependencies,selection:pin?{commit:value}:{branch:value}}
  const duplicate=!original&&data.branches.some(b=>b.tracking===tracking)
  const valid=!duplicate&&validTracking(draft)
  const badId=(id:string)=>id.length>0&&!validId(id)
  const badSelection=value.length>0&&[tracking,profile,dependencies].every(validId)&&!validTracking(draft)
  const hint=useId()
  return <form className="aux-card" onSubmit={e=>{e.preventDefault()
    if(valid) submit({action:original?'rebind':'track',...draft})
  }}>
    <div className="aux-line">
      <label>跟踪标识<input className="field" value={tracking} disabled={!!original}
        aria-invalid={duplicate||badId(tracking)} onChange={e=>setTracking(e.target.value)}/></label>
      <label>跟踪方式<select className="field" value={pin?'commit':'branch'} onChange={e=>{
        setPin(e.target.value==='commit');setValue('')
      }}><option value="branch">分支</option><option value="commit">固定提交</option></select></label>
      <label>{pin?'完整提交号':'分支短名'}<input className="field" value={value}
        aria-invalid={badSelection} aria-describedby={badSelection?hint:undefined} onChange={e=>setValue(e.target.value)}/></label>
      <label>构建配置标识<input className="field" value={profile} aria-invalid={badId(profile)} onChange={e=>setProfile(e.target.value)}/></label>
      <label>依赖快照标识<input className="field" value={dependencies} aria-invalid={badId(dependencies)} onChange={e=>setDependencies(e.target.value)}/></label>
    </div>
    {badSelection && <Notice id={hint} tone="error">{pin?'提交号须为 40 或 64 位小写十六进制数':'分支短名无效'}</Notice>}
    {[tracking,profile,dependencies].some(badId) && <Notice tone="error">标识限字母、数字、点、下划线和连字符，最长 128 字节</Notice>}
    {duplicate && <Notice tone="error">跟踪标识已存在</Notice>}
    {original && <p>按新配置同步 {original.tracking}，保留历史快照。</p>}
    <div className="aux-line"><button type="button" onClick={close}>放弃编辑</button>
      <button disabled={!valid}>{original?'确认重绑':'确认添加跟踪'}</button></div>
  </form>
}

function Controls({scope,data,submit}:{scope:SyncScope;data:SyncStatus;submit:Submit}) {
  const [edit,setEdit]=useState<'new'|TrackedBranch>()
  const [remove,setRemove]=useState<string>()
  return <>
    <div className="aux-line">
      <strong>{data.running?'同步中':data.manual_pending?'手动同步排队中':'同步空闲'}</strong>
      <span>最近成功 · {time(data.last_success)}</span>
      <span>下次同步 · {data.enabled&&!data.paused?time(data.next_sync):'—'}</span>
    </div>
    {data.failure && <Notice tone={data.failure==='CANCELLED'?'info':'error'}>上次同步 · {failureLabels[data.failure]}</Notice>}
    <fieldset disabled={!!edit||!!remove} data-sync-draft={!!edit||!!remove||undefined}>
      <Policy data={data} submit={submit}/>
      <div className="aux-line">
        {data.running||data.manual_pending ? <button onClick={()=>submit({action:'cancel'})}>取消本次同步</button> :
          <button disabled={data.paused||!data.branches.length} onClick={()=>submit({action:'sync'})}>立即同步</button>}
        <button onClick={()=>setEdit('new')}>添加跟踪</button>
      </div>
      {!data.branches.length ? <Notice>暂无跟踪目标</Notice> :
        <div className="workspace-table"><table aria-label="分支同步状态">
          <thead><tr><th>跟踪目标</th><th>构建与依赖</th><th>远端提交</th><th>发布提交</th><th>最近成功</th><th>操作</th></tr></thead>
          <tbody>{data.branches.map(b=><tr key={b.tracking}>
            <th scope="row" aria-label={('branch' in b.selection?'跟踪分支 · '+b.selection.branch:
              '固定提交 · '+b.selection.commit)+' · '+b.tracking+
              (b.tracking===data.default_tracking?' · 默认':'')+(b.missing?' · 引用失联':'')}>
              {b.tracking}{b.tracking===data.default_tracking?' · 默认':''}
              <small>{'branch' in b.selection?b.selection.branch:'固定 · '+b.selection.commit}</small>
              {b.missing&&<strong>引用失联</strong>}</th>
            <td>{b.profile}<small>{b.dependencies}</small></td>
            <td><code>{b.remote_commit??'—'}</code></td>
            <td><code>{b.published_commit??'—'}</code>
              {b.release&&<button onClick={()=>navigate({page:'overview',context:{workspace:scope.workspace,release:b.release!}})}>打开发布 {b.release}</button>}</td>
            <td>{time(b.last_success)}{b.failure&&!(b.missing&&b.failure==='MISSING')&&<strong>{failureLabels[b.failure]}</strong>}</td>
            <td><button aria-label={'设为默认 '+b.tracking} disabled={b.missing||b.tracking===data.default_tracking}
              onClick={()=>submit({action:'set_default',tracking:b.tracking})}>设为默认</button>
              <button aria-label={'重绑 '+b.tracking} onClick={()=>setEdit(b)}>重绑</button>
              <button aria-label={'取消跟踪 '+b.tracking} onClick={()=>setRemove(b.tracking)}>取消跟踪</button></td>
          </tr>)}</tbody>
        </table></div>}
    </fieldset>
    {remove && <div className="aux-line"><strong>停止跟踪 {remove}，保留历史快照。</strong>
      <button onClick={()=>setRemove(undefined)}>返回</button>
      <button onClick={()=>submit({action:'untrack',tracking:remove})}>确认取消跟踪</button></div>}
    {edit && <EditTracking original={edit==='new'?undefined:edit} data={data} submit={submit} close={()=>setEdit(undefined)}/>}
  </>
}

export function SyncPanel({scope,host,navigation,watch=false}:{
  scope:SyncScope;host:SyncHost;navigation?:(data:SyncStatus,busy:boolean)=>ReactNode;watch?:boolean
}) {
  const [data,setData]=useState<SyncStatus>()
  const [failure,setFailure]=useState<ErrorCode>()
  const [busy,setBusy]=useState(false)
  const [automatic,setAutomatic]=useState(false)
  const current=useRef<AbortController|null>(null)
  const panel=useRef<HTMLDivElement>(null)
  const restore=useRef<string|undefined>(undefined)
  const {workspace,repository}=scope
  useLayoutEffect(()=>{
    if(busy||!restore.current)return
    const name=restore.current
    restore.current=undefined
    if(document.activeElement!==document.body)return
    const target=failure?'refresh':name==='apply'?'period':name
    panel.current?.querySelector<HTMLElement>('[data-policy="'+target+'"]')?.focus()
  },[busy,failure,data])
  async function request(command?:SyncCommand,background=false) {
    if(current.current||(command&&!data)) return
    const trigger=document.activeElement
    restore.current=trigger instanceof HTMLElement&&panel.current?.contains(trigger)?trigger.dataset.policy:undefined
    const controller=new AbortController()
    current.current=controller
    setAutomatic(background)
    setBusy(true)
    setFailure(undefined)
    try {
      const args=command&&data ? {workspace,repository,revision:data.revision,...command} :
        {workspace,repository,action:'status' as const}
      const response=await host.request(args,controller.signal)
      if(controller.signal.aborted) return
      setData(checkStatus(scope,response,data))
    } catch(error) {
      if(controller.signal.aborted) return
      const code=error instanceof ServiceError?error.code:'UNAVAILABLE'
      if(code==='UNAUTHORIZED'||code==='FORBIDDEN'||code==='BAD_FRAME') setData(undefined)
      setFailure(code)
    } finally {
      if(current.current===controller) {current.current=null;setBusy(false);setAutomatic(false)}
    }
  }
  useEffect(()=>{
    setData(undefined)
    void request()
    return ()=>{current.current?.abort();current.current=null}
  },[host,workspace,repository])
  const confirmed=data!==undefined&&data.workspace===workspace&&data.repository===repository
  useEffect(()=>{
    if(!watch||!confirmed||failure||busy)return
    const active=data.running||data.manual_pending
    if(!active&&(!data.enabled||data.paused||!data.branches.length))return
    // Observe the scheduler only. A status read must never enqueue work,
    // discard an edit on revision change or interrupt keyboard navigation.
    const due=data.next_sync===null?data.interval_seconds*1000:Number(data.next_sync)*1000-Date.now()
    const delay=active?2000:Math.max(5000,Math.min(due,60000))
    let timer:number
    function refresh(){
      window.clearTimeout(timer)
      const root=panel.current
      if(!root||document.hidden||current.current)return
      const focus=document.activeElement
      if(root.querySelector('[data-sync-draft]')||
        (focus&&root.contains(focus)&&focus.closest('fieldset')&&!focus.matches('button[data-policy]'))){
        timer=window.setTimeout(refresh,2000)
        return
      }
      // A synchronous host may return the same status object and React may
      // batch away the busy transition. Keep one timer in that case too.
      timer=window.setTimeout(refresh,delay)
      void request(undefined,true)
    }
    if(!document.hidden)timer=window.setTimeout(refresh,delay)
    document.addEventListener('visibilitychange',refresh)
    return ()=>{
      window.clearTimeout(timer)
      document.removeEventListener('visibilitychange',refresh)
    }
  },[watch,confirmed,data,host,workspace,repository,failure,busy])
  if(failure==='FORBIDDEN'||failure==='UNAUTHORIZED') return <Feedback code={failure}/>
  // A previous branch failure can survive into a retry. Only the scheduler
  // knows whether a new job is running, independently of that history.
  const moving=confirmed&&data.running&&!data.paused&&(!busy||automatic)&&!failure
  return <div className="aux sync" ref={panel}>
    <Announcement text={confirmed&&!failure?
      [data.running?'同步执行中':data.manual_pending?'已加入同步队列':'同步空闲',
        !data.enabled?'未启用周期':data.paused?'周期暂停':'周期 '+data.interval_seconds+' 秒',
        '跟踪目标 '+data.branches.length+' 个'].join('，'):''}/>
    <div className="aux-line">
      {confirmed&&<BrandScene key={moving?'active':'still'} variant="sync" paused={!moving} style={{width:80}}/>}
      <button data-policy="refresh" disabled={busy} onClick={()=>request()}>刷新同步状态</button>
      {busy&&!automatic&&<Notice>正在核对同步状态…</Notice>}
    </div>
    {failure && <Notice tone="error">{failure==='STALE_PARENT'?'跟踪配置已变化':'未能核对同步状态'}</Notice>}
    {confirmed&&!failure&&navigation?.(data,busy)}
    {confirmed&&
      <fieldset aria-busy={busy} disabled={busy||!!failure}><Controls key={data.revision} scope={scope} data={data} submit={request}/></fieldset>}
  </div>
}
