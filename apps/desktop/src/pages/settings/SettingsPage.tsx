import {Button as UiButton} from '../../components/ui/Button'
import {Switch} from '@/preview/ui/switch'
import { useEffect, useId, useLayoutEffect, useRef, useState, useSyncExternalStore } from 'react'
import {Keyboard,ShieldOff,Monitor} from 'lucide-react'
import type { Release } from '../../api/contracts'
import { shortcuts } from '../../navigation/keyboard'
import { Notice } from '../../ui/Controls'
import { usePinned } from '../pinned'
import './settings.css'

type Preferences={large:boolean; reduceMotion:boolean; hideActivity:boolean}
const key='triai.reading.1'
const changed='triai:reading'
function read():Preferences {
  try {
    const stored=JSON.parse(localStorage.getItem(key) || '{}')
    return {large:stored.large===true,reduceMotion:stored.reduceMotion===true,hideActivity:stored.hideActivity===true}
  } catch {return {large:false,reduceMotion:false,hideActivity:false}}
}
function subscribe(listener:()=>void) {
  window.addEventListener(changed,listener)
  window.addEventListener('storage',listener)
  return ()=>{
    window.removeEventListener(changed,listener)
    window.removeEventListener('storage',listener)
  }
}
export function useActivityVisible(){
  return useSyncExternalStore(subscribe,()=>!read().hideActivity)
}
export function useReadingPreferences() {
  useLayoutEffect(()=>{
    const root=document.documentElement
    function apply() {
      const prefs=read()
      root.toggleAttribute('data-large-reading',prefs.large)
      root.toggleAttribute('data-hide-activity',prefs.hideActivity)
      root.toggleAttribute('data-reduce-motion',prefs.reduceMotion)
    }
    apply()
    const unsubscribe=subscribe(apply)
    return ()=>{
      unsubscribe()
      root.removeAttribute('data-large-reading')
      root.removeAttribute('data-hide-activity')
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
function usePreferenceEditor() {
  const [prefs,setPrefs]=useState(read)
  const [failed,fail]=useState(false)
  useEffect(()=>{
    const restore=()=>setPrefs(read())
    return subscribe(restore)
  },[])
  function save(field:keyof Preferences,value:boolean) {
    try {
      const next={...read(),[field]:value}
      const encoded=JSON.stringify(next)
      localStorage.setItem(key,encoded)
      if(localStorage.getItem(key)!==encoded)throw new Error()
      setPrefs(next);fail(false)
      window.dispatchEvent(new Event(changed))
    } catch {fail(true)}
  }
  return {prefs,save,failed}
}
export function ActivityPreference(){
  const {prefs,save,failed}=usePreferenceEditor()
  return <>
    <label>在概览显示查询动态<Switch checked={!prefs.hideActivity} onCheckedChange={checked=>save('hideActivity',!checked)}/></label>
    {failed&&<Notice tone="error">保存失败</Notice>}
  </>
}
export function ReadingPreferences({appearance=false}:{appearance?:boolean}={}) {
  const {prefs,save,failed}=usePreferenceEditor()
  if(appearance)return <>
    <label>减少动态效果<Switch checked={prefs.reduceMotion} onCheckedChange={checked=>save('reduceMotion',checked)}/></label>
    <label>放大正文<Switch checked={prefs.large} onCheckedChange={checked=>save('large',checked)}/></label>
    {failed && <Notice tone="error">保存失败</Notice>}
  </>
  return <div className="aux-card">
    <h2 aria-label={appearance?'显示偏好':'本机阅读偏好'}><Monitor aria-hidden/>{appearance?'显示偏好':'阅读偏好'}</h2>
    <label><Switch checked={prefs.large} onCheckedChange={checked=>save('large',checked)}/> 放大正文</label>
    <label><Switch checked={prefs.reduceMotion} onCheckedChange={checked=>save('reduceMotion',checked)}/> 减少动态效果</label>
    {failed && <Notice tone="error">保存失败</Notice>}
  </div>
}
export function LocalSettings({appearance=false}:{appearance?:boolean}={}){
  if(appearance)return <ReadingPreferences appearance/>
  return <div className="aux-split">
    <ReadingPreferences/>
    <div className="aux-card"><h2><Keyboard aria-hidden/>快捷键</h2>
      <p>命令面板 <kbd>{/Mac|iPhone|iPad/.test(navigator.platform)?'⌘ K':'Ctrl K'}</kbd></p>
      <p>关闭面板 <kbd>{shortcuts.cancel}</kbd></p>
      <p>列表导航 <kbd>{shortcuts.backward}</kbd> <kbd>{shortcuts.forward}</kbd></p>
    </div>
  </div>
}

export function Revoke({workspace,run,windowOnly=false}:{
  workspace:string;run:(signal:AbortSignal)=>Promise<void>;windowOnly?:boolean
}){
  const consequence=useId()
  const [status,setStatus]=useState<'idle'|'confirm'|'busy'|'denied'|'revoked'>('idle')
  const active=useRef<AbortController|null>(null)
  const trigger=useRef<HTMLButtonElement>(null)
  const cancel=useRef<HTMLButtonElement>(null)
  const restore=useRef(false)
  useLayoutEffect(()=>()=>active.current?.abort(),[])
  useLayoutEffect(()=>{
    if(status==='confirm')cancel.current?.focus()
    else if(restore.current&&status!=='busy'){
      restore.current=false
      trigger.current?.focus()
    }
  },[status])
  async function revoke() {
    if (status!=='confirm' || active.current) return
    const controller=new AbortController()
    active.current=controller
    setStatus('busy')
    try {
      await run(controller.signal)
      if (!controller.signal.aborted) setStatus('revoked')
    } catch {
      if (!controller.signal.aborted) setStatus('denied')
    } finally {active.current=null}
  }
  if(status==='revoked')return <Notice>授权已撤销</Notice>
  if(status==='confirm')return <div className="aux-line settings-confirm" role="group" aria-label="确认撤销授权"
    onKeyDown={e=>{if(e.key==='Escape'){e.preventDefault();e.stopPropagation();setStatus('idle')}}}>
    <p id={consequence}>{windowOnly?'将关闭当前窗口对工作区 '+workspace+' 的访问，并清除已打开的原文。':
      '将关闭工作区 '+workspace+' 及受限原文。'}</p>
    <UiButton ref={cancel} onClick={()=>setStatus('idle')}>取消</UiButton>
    <UiButton aria-describedby={consequence} onClick={()=>void revoke()}>确认撤销</UiButton>
  </div>
  return <>
    {status==='denied'&&<Notice tone="error">撤销未确认</Notice>}
    <UiButton ref={trigger} aria-label={status==='busy'?'撤销中':windowOnly?'撤销当前窗口授权':'撤销工作区授权'} disabled={status==='busy'}
      onClick={()=>{restore.current=true;setStatus('confirm')}}>
      <ShieldOff aria-hidden/>{status==='busy'?'撤销中':windowOnly?'撤销当前窗口授权':'撤销'}
    </UiButton>
  </>
}

export function SettingsPage({context,host}:{context:Release;host:SettingsHost}) {
  const {data,reload}=usePinned(context,host.read)
  const {revoke}=host
  return <div className="aux settings">
    <LocalSettings/>
    <h2>工作区授权</h2>
    {data===false?<><Notice tone="error">授权检查失败</Notice><UiButton onClick={reload}>重试</UiButton></>:
      !data?<Notice>授权检查中</Notice>:<>
        <p>{context.workspace} · {data.connected?'已连接':'已断开'} · 原文{data.readSource?'已授权':'未授权'}</p>
        {data.connected && data.canRevoke && revoke && <Revoke workspace={context.workspace}
          key={data.generation} run={signal=>revoke({...context,generation:data.generation},signal)}/>}
      </>}
  </div>
}
