import { useEffect, useRef, useState } from 'react'
import { ServiceError } from '../../api/contracts'
import type { LocalInput } from '../../api/local.generated'
import { Field, Notice } from '../../ui/Controls'

export type Binding = {slot:string; repository:string; branch:string; commit:string}
export type Configuration = {
  revision:string
  profile:string
  profiles:readonly string[]
  mounts:readonly Binding[]
  refs:readonly Omit<Binding,'slot'>[]
}
// The adapter owns the staged configuration handle. It must check the expected
// commit for every branch, including unchanged slots, before saving.
export interface BindingHost {
  read(scope:LocalInput['workspace_get'], signal:AbortSignal):Promise<Configuration>
  save(request:Omit<LocalInput['workspace_save'],'configuration'> & {
    profile:string; mounts:readonly Binding[]
  }, signal:AbortSignal):Promise<Configuration>
}

function differences(before:Configuration,after:Configuration) {
  const lines:string[]=[]
  if (after.profile!==before.profile) lines.push('构建配置 · '+before.profile+' → '+after.profile)
  for (const old of before.mounts) {
    const current=after.mounts.find(item=>item.slot===old.slot)
    if (!current) lines.push(old.slot+' · 已移除')
    else if (current.repository!==old.repository || current.branch!==old.branch || current.commit!==old.commit) {
      const from=old.repository===current.repository?'':old.repository+' '
      const to=old.repository===current.repository?'':current.repository+' '
      lines.push(old.slot+' · '+from+old.branch+' '+old.commit+' → '+to+current.branch+' '+current.commit)
    }
  }
  for (const current of after.mounts) {
    if (!before.mounts.some(item=>item.slot===current.slot))
      lines.push(current.slot+' · 已添加 '+current.repository+' '+current.branch+' '+current.commit)
  }
  return lines
}

export function BindingEditor({host,workspace,onSave}: {host:BindingHost;workspace:string;onSave?:()=>void}) {
  const [base,setBase] = useState<Configuration>()
  const [edits,setEdits] = useState(new Map<string,Binding>())
  const [profile,setProfile] = useState<string>()
  const [message,setMessage] = useState('')
  const [changes,setChanges] = useState<string[]>([])
  const [conflict,setConflict] = useState(false)
  const [busy,setBusy] = useState(false)
  const [confirm,setConfirm] = useState(false)
  const request = useRef<AbortController | null>(null)

  async function perform(operation:'read'|'save'|'refresh') {
    if (request.current) return
    const controller = new AbortController()
    request.current = controller
    setBusy(true)
    setMessage('')
    setChanges([])
    setConfirm(false)
    try {
      const result = operation === 'save' && base
        ? await host.save({workspace,revision:base.revision,profile:profile ?? base.profile,
            mounts:base.mounts.map(m => edits.get(m.slot) ?? m)},controller.signal)
        : await host.read({workspace},controller.signal)
      if (controller.signal.aborted) return
      if (base && operation!=='read') setChanges(differences(base,result))
      setBase(result)
      if (operation === 'refresh') {
        // Re-resolve only the user's own choices. Never overwrite fresh,
        // unrelated host edits with a stale snapshot.
        setEdits(current => new Map([...current].map(([slot,edit]):[string,Binding] => {
          const ref = result.refs.find(r => r.repository === edit.repository && r.branch === edit.branch)
          return [slot,ref ? {...ref,slot} : edit]
        })))
        setMessage('修订已刷新，请核对草稿')
      } else {
        setEdits(new Map())
        setProfile(undefined)
        if (operation === 'save') {
          setMessage('绑定已保存')
          onSave?.()
        }
      }
      setConflict(false)
    } catch (error) {
      if (controller.signal.aborted) return
      const stale = error instanceof ServiceError && error.code === 'STALE_PARENT'
      const busy=error instanceof ServiceError && error.code==='BUSY'
      setConflict(stale || operation === 'refresh' || (!!base && !busy))
      setMessage(stale ? '分支或配置已变化，草稿已保留' :
        busy ? '管理通道忙，请重试' :
        operation === 'save' ? '保存绑定失败' : '读取绑定失败')
    } finally {
      if (request.current === controller) {
        request.current = null
        setBusy(false)
      }
    }
  }
  useEffect(() => {
    void perform('read')
    return () => { request.current?.abort(); request.current = null }
  },[host,workspace])

  if (!base) return busy ? <Notice>正在读取绑定…</Notice> : <>
    <Notice tone="error">{message}</Notice><button aria-label="重试读取绑定" onClick={() => perform('read')}>重试</button>
  </>
  const staleSlots = [...edits.values()].filter(edit =>
    !base.mounts.some(m => m.slot === edit.slot && m.repository === edit.repository)
    || !base.refs.some(r => r.repository === edit.repository && r.branch === edit.branch && r.commit === edit.commit))
  const diffs = base.mounts.filter(old => {
    const next = edits.get(old.slot)
    return next && (next.branch !== old.branch || next.commit !== old.commit)
  })
  const changedProfile = profile !== undefined && profile !== base.profile
  const invalidProfile = !base.profiles.includes(profile ?? base.profile)
  const invalid = staleSlots.length > 0 || invalidProfile
  const locked = busy || confirm || conflict
  const shared=[...new Set(base.mounts.map(m=>m.repository))].filter(repo=>
    base.mounts.filter(m=>m.repository===repo).length>1)
  return <div className="workspace-content" aria-label="分支绑定">
    <div className="workspace-line"><h2>分支与依赖</h2><small>修订 {base.revision}</small></div>
    <Field label="构建配置" value={profile ?? base.profile} disabled={locked} onChange={e => {
      setProfile(e.target.value===base.profile?undefined:e.target.value)
      setChanges([])
      setMessage('')
    }}>
      {invalidProfile && <option disabled>{profile ?? base.profile}</option>}
      {base.profiles.map(name => <option key={name}>{name}</option>)}
    </Field>
    <div className="workspace-table"><table>
      <thead><tr><th>挂载槽</th><th>仓库</th><th>分支</th><th>提交</th></tr></thead>
      <tbody>{base.mounts.map(old => {
        const draft=edits.get(old.slot)
        const current = draft?.repository===old.repository ? draft : old
        const choices = base.refs.filter(ref => ref.repository === old.repository)
        return <tr key={old.slot}>
          <th scope="row">{old.slot}</th><td>{old.repository}</td>
          <td><select className="field" aria-label={old.slot + ' 分支'} disabled={locked} value={current.branch}
            onChange={event => {
              const ref = choices.find(r => r.branch === event.target.value)
              if (!ref) return
              const next = new Map(edits)
              if (ref.branch === old.branch && ref.commit === old.commit) next.delete(old.slot)
              else next.set(old.slot,{slot:old.slot,...ref})
              setEdits(next)
              setChanges([])
              setMessage('')
            }}>
            {!choices.some(r=>r.branch===current.branch) && <option disabled>{current.branch}</option>}
            {choices.map(ref => <option key={ref.branch}>{ref.branch}</option>)}
          </select></td>
          <td><code>{current.commit}</code></td>
        </tr>
      })}</tbody>
    </table></div>
    {shared.map(repo=><p key={repo}>{repo} · {base.mounts.filter(m=>m.repository===repo).map(m=>{
      const draft=edits.get(m.slot)
      const current=draft?.repository===repo?draft:m
      return current.slot+' @ '+current.commit.slice(0,12)
    }).join('、')}</p>)}
    {changes.length>0 && <div aria-label="已生效变更">
      <strong>已生效变更</strong>
      {changes.map((line,index)=><p key={index}>{line}</p>)}
    </div>}
    {(changedProfile || diffs.length>0) && <strong>{confirm?'确认以下变更':'待保存变更'}</strong>}
    {changedProfile && <p>构建配置 · {base.profile} → {profile}</p>}
    {diffs.map(old => {
      const next = edits.get(old.slot)!
      return <p key={old.slot}>{old.slot} · {old.branch} {old.commit} → {next.branch} {next.commit}</p>
    })}
    {message && <Notice tone={conflict || message.includes('失败') ? 'error':'info'}>{message}</Notice>}
    {invalidProfile && <Notice tone="error">配置已失效 · {profile ?? base.profile}</Notice>}
    {staleSlots.length > 0 && <Notice tone="error">挂载已失效 · {staleSlots.map(m => m.slot+' '+m.repository+' '+m.branch+' '+m.commit).join('、')}</Notice>}
    <div className="workspace-line">
      {conflict ? <>
        <button aria-label="刷新并保留草稿" disabled={busy} onClick={() => perform('refresh')}>刷新</button>
        <button disabled={busy} onClick={()=>perform('read')}>放弃草稿</button>
      </>
        : confirm ? <>
          <button disabled={busy} onClick={() => setConfirm(false)}>返回编辑</button>
          <button className="primary" disabled={busy} onClick={() => perform('save')}>确认保存</button>
        </> : <>
          <button disabled={busy} onClick={() => perform('read')}>放弃草稿</button>
          <button className="primary" disabled={busy || invalid || (!changedProfile && !diffs.length)}
            onClick={() => setConfirm(true)}>核对变更</button>
        </>}
    </div>
  </div>
}
