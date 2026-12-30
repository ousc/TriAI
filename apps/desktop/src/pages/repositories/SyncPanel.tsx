import {CalendarClock, CircleHelp, Equal, GitBranch, GitCommitHorizontal, GitCompareArrows, GitPullRequestClosed, Pin} from 'lucide-react'
import AISchedule from '@/components/kokonutui/ai-schedule'
import {Button as UiButton} from '../../components/ui/Button'
import { Select } from '@/components/ui/Select'
import { Input } from '../../components/ui/Fields'
import {useEffect,useId,useLayoutEffect,useRef,useState,type ReactNode} from 'react'
import {ServiceError,type ErrorCode} from '../../api/contracts'
import {Notice} from '../../ui/Controls'
import {BrandScene} from '../../ui/brand'
import {Feedback} from '../../ui/feedback/Feedback'
import {Announcement} from '../../ui/accessibility/Reading'
import {navigate} from '../../navigation/routes'
import {checkStatus,failureLabels,validId,validTracking,type SyncCommand,type SyncHost,
  type SyncScope,type SyncStatus,type TrackedBranch,type Tracking} from './sync'
import {Disclosure} from '../../components/ui/Disclosure'
import './sync.css'
import './commit-pair.css'

function time(seconds:string|null) {
  if(seconds===null) return '—'
  const date=new Date(Number(seconds)*1000)
  return Number.isFinite(date.getTime()) ? date.toLocaleString('zh-CN') : '时间不可用'
}

type Submit=(command:SyncCommand)=>void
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
      <label>跟踪标识<Input className="field" value={tracking} disabled={!!original}
        aria-invalid={duplicate||badId(tracking)} onChange={e=>setTracking(e.target.value)}/></label>
      <label>跟踪方式<Select aria-label="跟踪方式" value={pin?'commit':'branch'} onValueChange={nextValue=>{
        setPin(nextValue==='commit');setValue('')
      }}><Select.Option value="branch">分支</Select.Option><Select.Option value="commit">固定提交</Select.Option></Select></label>
      <label>{pin?'完整提交号':'分支短名'}<Input className="field" value={value}
        aria-invalid={badSelection} aria-describedby={badSelection?hint:undefined} onChange={e=>setValue(e.target.value)}/></label>
      <label>构建配置标识<Input className="field" value={profile} aria-invalid={badId(profile)} onChange={e=>setProfile(e.target.value)}/></label>
      <label>依赖快照标识<Input className="field" value={dependencies} aria-invalid={badId(dependencies)} onChange={e=>setDependencies(e.target.value)}/></label>
    </div>
    {badSelection && <Notice id={hint} tone="error">{pin?'提交号须为 40 或 64 位小写十六进制数':'分支短名无效'}</Notice>}
    {[tracking,profile,dependencies].some(badId) && <Notice tone="error">标识限字母、数字、点、下划线和连字符，最长 128 字节</Notice>}
    {duplicate && <Notice tone="error">跟踪标识已存在</Notice>}
    {original && <p>按新配置同步 {original.tracking}，保留历史快照。</p>}
    <div className="aux-line"><UiButton type="button" onClick={close}>放弃编辑</UiButton>
      <UiButton disabled={!valid}>{original?'确认重绑':'确认添加跟踪'}</UiButton></div>
  </form>
}

// Equality only says that the two observed commit IDs match. It tells us
// nothing about ancestry, the active build profile, or scheduler progress.
function CommitPair({branch}:{branch:TrackedBranch}) {
  const {remote_commit:remote,published_commit:published,missing}=branch
  const comparable=!missing&&remote!==null&&published!==null
  const equal=comparable&&remote===published
  const Icon=missing?GitPullRequestClosed:!comparable?CircleHelp:equal?Equal:GitCompareArrows
  const label=missing?'引用失联':!remote?'远端未知':!published?'尚未发布':equal?'提交一致':'提交不同'
  // A previously observed remote value can survive a missing reference.
  // Keep both full strings in the document for copying and verification.
  return <div className="commit-pair">
    <div>
      <small>{missing&&remote?'上次检测到':'检测到的提交'}</small>
      {remote?<code title={remote}>{remote}</code>:<span>{missing?'未找到引用':'未知'}</span>}
    </div>
    <div className="commit-match" data-state={missing?'missing':!comparable?'unknown':equal?'equal':'different'}>
      <Icon aria-hidden size={17}/><span>{label}</span>
    </div>
    <div>
      <small>已发布提交</small>
      {published?<code title={published}>{published}</code>:<span>暂无发布</span>}
    </div>
  </div>
}

function Controls({scope,data,submit}:{scope:SyncScope;data:SyncStatus;submit:Submit}) {
  const [edit,setEdit]=useState<'new'|TrackedBranch>()
  const [remove,setRemove]=useState<string>()
  return <>
    <div className="aux-line">
      <strong>{data.running?'同步中':data.manual_pending?'手动同步排队中':'同步空闲'}</strong>
    </div>
    {data.failure && <Notice tone={data.failure==='CANCELLED'?'info':'error'}>上次同步 · {failureLabels[data.failure]}</Notice>}
    <fieldset inert={!!edit||!!remove} disabled={!!edit||!!remove} data-sync-draft={!!edit||!!remove||undefined}>
      <h2 className="repository-section"><CalendarClock aria-hidden/>同步计划</h2>
      <AISchedule
        enabled={data.enabled} paused={data.paused} seconds={data.interval_seconds}
        lastSuccess={data.last_success} nextSync={data.next_sync}
        onConfigure={policy=>submit({action:'configure',...policy})}/>
      <div className="aux-line">
        {data.running||data.manual_pending ? <UiButton onClick={()=>submit({action:'cancel'})}>取消本次同步</UiButton> :
          <UiButton disabled={data.paused||!data.branches.length} onClick={()=>submit({action:'sync'})}>立即同步</UiButton>}
        <UiButton onClick={()=>setEdit('new')}>添加跟踪</UiButton>
      </div>
      <h2 className="repository-section"><GitBranch aria-hidden/>分支与版本</h2>
      {!data.branches.length ? <Notice>暂无跟踪目标</Notice> :
        <>
          <div className="tracking-list">
            {data.branches.map(b=>{
              const release=b.release
              const fixed='commit' in b.selection
              return <div key={b.tracking} className="tracking-pair">
                <div className="tracking-line">
                  {fixed?<Pin aria-hidden size={16}/>:<GitBranch aria-hidden size={16}/>}
                  <strong>{'branch' in b.selection?<bdi>{b.selection.branch}</bdi>:'固定提交'}</strong>
                  <small>{b.tracking}{b.tracking===data.default_tracking?' · 默认':''}</small>
                  {fixed&&'commit' in b.selection&&<code title={b.selection.commit}>{b.selection.commit}</code>}
                </div>
                <CommitPair branch={b}/>
                <div className="tracking-line">
                  <small>最近成功 · {b.last_success===null?'暂无记录':time(b.last_success)}</small>
                  {b.failure&&!(b.missing&&b.failure==='MISSING')&&
                    <span className="tracking-failure">上次同步 · {failureLabels[b.failure]}</span>}
                  {release&&<UiButton type="button" title={release} aria-label={'打开发布 '+release}
                    onClick={()=>navigate({page:'overview',context:{workspace:scope.workspace,release}})}>
                    <GitCommitHorizontal aria-hidden size={16}/>打开发布
                  </UiButton>}
                </div>
                <div className="tracking-line tracking-actions">
                  <UiButton type="button" aria-label={'设为默认 '+b.tracking} disabled={b.missing||b.tracking===data.default_tracking}
                    onClick={()=>submit({action:'set_default',tracking:b.tracking})}>设为默认</UiButton>
                  <UiButton type="button" aria-label={'重绑 '+b.tracking} onClick={()=>setEdit(b)}>重绑</UiButton>
                  <UiButton type="button" aria-label={'取消跟踪 '+b.tracking} onClick={()=>setRemove(b.tracking)}>取消跟踪</UiButton>
                </div>
              </div>
            })}
          </div>
          <Disclosure label="核对完整提交与配置" lazy>
            <div className="workspace-table"><table aria-label="分支同步状态">
              <thead><tr><th>跟踪目标</th><th>构建配置</th><th>依赖快照</th><th>检测到的提交</th><th>已发布提交</th><th>发布版本</th><th>最近成功</th></tr></thead>
              <tbody>{data.branches.map(b=><tr key={b.tracking}>
                <th scope="row">{b.tracking}{b.tracking===data.default_tracking?' · 默认':''}
                  <small>{'branch' in b.selection?b.selection.branch:'固定 · '+b.selection.commit}</small>
                  {b.missing&&<strong>引用失联</strong>}</th>
                <td>{b.profile}</td><td>{b.dependencies}</td>
                <td><code>{b.remote_commit??'未知'}</code></td>
                <td><code>{b.published_commit??'未发布'}</code></td>
                <td>{b.release??'未发布'}</td>
                <td>{time(b.last_success)}{b.failure&&!(b.missing&&b.failure==='MISSING')&&<strong>{failureLabels[b.failure]}</strong>}</td>
              </tr>)}</tbody>
            </table></div>
          </Disclosure>
        </>}
    </fieldset>
    {remove && <div className="aux-line"><strong>停止跟踪 {remove}，保留历史快照。</strong>
      <UiButton onClick={()=>setRemove(undefined)}>返回</UiButton>
      <UiButton onClick={()=>submit({action:'untrack',tracking:remove})}>确认取消跟踪</UiButton></div>}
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
      if(command&&!controller.signal.aborted)window.dispatchEvent(new Event('triai:index-activity'))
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
      <UiButton data-policy="refresh" disabled={busy} onClick={()=>request()}>刷新同步状态</UiButton>
      {busy&&!automatic&&<Notice>正在核对同步状态…</Notice>}
    </div>
    {failure && <Notice tone="error">{failure==='STALE_PARENT'?'跟踪配置已变化':'未能核对同步状态'}</Notice>}
    {confirmed&&!failure&&navigation?.(data,busy)}
    {confirmed&&
      <fieldset aria-busy={busy} inert={busy||!!failure} disabled={busy||!!failure}><Controls key={data.revision} scope={scope} data={data} submit={request}/></fieldset>}
  </div>
}
