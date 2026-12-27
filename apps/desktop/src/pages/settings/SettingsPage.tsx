import { useEffect, useId, useLayoutEffect, useRef, useState } from 'react'
import type { Release } from '../../api/contracts'
import { shortcuts } from '../../navigation/keyboard'
import { Notice } from '../../ui/Controls'
import { BrandScene } from '../../ui/brand'
import { usePinned } from '../pinned'
import './settings.css'

type Preferences={large:boolean; reduceMotion:boolean}
const key='triai.reading.1'
const changed='triai:reading'
function read():Preferences {
  try {
    const stored=JSON.parse(localStorage.getItem(key) || '{}')
    return {large:stored.large===true,reduceMotion:stored.reduceMotion===true}
  } catch {return {large:false,reduceMotion:false}}
}
export function useReadingPreferences() {
  useLayoutEffect(()=>{
    const root=document.documentElement
    function apply() {
      const prefs=read()
      root.toggleAttribute('data-large-reading',prefs.large)
      root.toggleAttribute('data-reduce-motion',prefs.reduceMotion)
    }
    apply()
    window.addEventListener(changed,apply)
    window.addEventListener('storage',apply)
    return ()=>{
      window.removeEventListener(changed,apply)
      window.removeEventListener('storage',apply)
      root.removeAttribute('data-large-reading')
      root.removeAttribute('data-reduce-motion')
    }
  },[])
}

type Access=Release & {
  connected:boolean; generation:string; readSource:boolean; canRevoke:boolean
}
export type SettingsHost = {
  read:(scope:Release,signal:AbortSignal)=>Promise<Access>
  // Successful revocation must abort the shared grant before acknowledging.
  revoke?:(input:Release & {generation:string},signal:AbortSignal)=>Promise<void>
}
export function ReadingPreferences() {
  const [prefs,setPrefs]=useState(read)
  const [failed,fail]=useState(false)
  function save(next:Preferences) {
    try {
      localStorage.setItem(key,JSON.stringify(next))
      setPrefs(next);fail(false)
      window.dispatchEvent(new Event(changed))
    } catch {fail(true)}
  }
  return <div className="aux-card">
    <h2 aria-label="本机阅读偏好"><BrandScene variant="mark" staticFrame/>阅读偏好</h2>
    <label><input type="checkbox" checked={prefs.large} onChange={e=>save({...prefs,large:e.target.checked})}/> 放大正文</label>
    <label><input type="checkbox" checked={prefs.reduceMotion} onChange={e=>save({...prefs,reduceMotion:e.target.checked})}/> 减少动态效果</label>
    {failed && <Notice tone="error">保存失败</Notice>}
  </div>
}
export function SettingsPage({context,host}:{context:Release;host:SettingsHost}) {
  const consequence=useId()
  const [status,setStatus]=useState<'idle'|'confirm'|'busy'|'denied'|'revoked'>('idle')
  const active=useRef<AbortController|null>(null)
  useEffect(()=>()=>active.current?.abort(),[])
  const {data,reload}=usePinned(context,host.read)
  async function revoke() {
    if (!data || !data.connected || !data.canRevoke || !host.revoke || status!=='confirm' || active.current) return
    const controller=new AbortController()
    active.current=controller
    setStatus('busy')
    try {
      await host.revoke({...context,generation:data.generation},controller.signal)
      if (!controller.signal.aborted) setStatus('revoked')
    } catch {
      if (!controller.signal.aborted) setStatus('denied')
    } finally {active.current=null}
  }
  return <div className="aux">
    <div className="aux-split">
      <ReadingPreferences/>
      <div className="aux-card"><h2>快捷键</h2>
        <p>搜索 <kbd>{shortcuts.search}</kbd></p><p>关闭对话框 <kbd>{shortcuts.cancel}</kbd></p>
        <p>列表导航 <kbd>{shortcuts.backward}</kbd> <kbd>{shortcuts.forward}</kbd></p>
      </div>
    </div>
    <h2>工作区授权</h2>
    {status==='revoked'?<Notice>授权已撤销</Notice>:data===false?<><Notice tone="error">授权检查失败</Notice><button onClick={reload}>重试</button></>:
      !data?<Notice>授权检查中</Notice>:<>
        <p>{context.workspace} · {data.connected?'已连接':'已断开'} · 原文{data.readSource?'已授权':'未授权'}</p>
        {status==='denied' && <Notice tone="error">撤销未确认</Notice>}
        {data.connected && data.canRevoke && host.revoke &&
          (status==='confirm'?<div className="aux-line">
            <p id={consequence}>将关闭工作区 {context.workspace} 及受限原文。</p>
            <button onClick={()=>setStatus('idle')}>取消</button>
            <button aria-describedby={consequence} onClick={()=>void revoke()}>确认撤销</button>
          </div>:<button aria-label={status==='busy'?'撤销中':'撤销工作区授权'} disabled={status==='busy'}
            onClick={()=>setStatus('confirm')}>{status==='busy'?'撤销中':'撤销'}</button>)}
      </>}
  </div>
}
