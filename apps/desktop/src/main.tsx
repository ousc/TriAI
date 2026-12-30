import {workspaceBrowser} from '@/api/workspaceBrowser'
import Splash from './ui/brand/Splash'
import { StrictMode } from 'react'
import { createRoot } from 'react-dom/client'
import './kokonut.css'
import './ui/brand/intro.css'
import './preview/desktop.css'
import { diagnose } from './api/diagnostics'

// Vite replaces MODE at build time. The release graph has no fixture imports.
const entry = workspaceBrowser && !('__TAURI_INTERNALS__' in window)
  ? import.meta.env.MODE==='web'
    ? import('./components/ui/sign-in').then(m=>m.SignInPage)
    : import('./browser-dev/Workspace').then(m=>m.BrowserWorkspace)
  : import.meta.env.MODE === 'web'
  ? import('./web/WebApp').then(module=>module.WebApp)
  : import.meta.env.MODE === 'sample'
  ? import('./SampleApp').then(module => module.SampleApp)
  : import('./App').then(module => module.DesktopApp)
const original=document.getElementById('intro')
const model=original?.cloneNode(true) as HTMLElement|undefined
let closeIntro: (()=>void)|undefined
function playIntro(intro:HTMLElement,launch:boolean){
  if(closeIntro)return
  const animation=createRoot(intro)
  const controller=new AbortController()
  const {signal}=controller
  const timeout=window.setTimeout(dismiss,11500)
  function frame(finished:boolean){
    if(!launch)return
    const host=window as Window & {__TAURI_INTERNALS__?:{invoke:(command:string,args:{finished:boolean})=>Promise<void>}}
    return host.__TAURI_INTERNALS__?.invoke('triai_intro_frame',{finished}).catch(()=>{})
  }
  function dismiss(){
    if(signal.aborted)return
    controller.abort()
    window.clearTimeout(timeout)
    const hidden=frame(true)
    const remove=()=>{animation.unmount();intro.remove();closeIntro=undefined}
    if(hidden)void hidden.then(remove)
    else remove()
  }
  closeIntro=dismiss
  if(launch){
    try {
      if(localStorage.getItem('triai.intro.seen')==='1')return dismiss()
      localStorage.setItem('triai.intro.seen','1')
    } catch {return dismiss()}
  }
  if(window.matchMedia('(prefers-reduced-motion: reduce)').matches)return dismiss()
  intro.hidden=false
  intro.dataset.launch=String(launch)
  animation.render(<Splash close={dismiss}/>)
  frame(false)
}
if(original)playIntro(original,true)
window.addEventListener('triai:replay-intro',()=>{
  if(!model||closeIntro)return
  const replay=model.cloneNode(true) as HTMLElement
  document.body.append(replay)
  playIntro(replay,false)
})
function fail(error:unknown){
  diagnose(error)
  closeIntro?.()
  const mount=document.getElementById('root')
  if(mount)mount.textContent='页面加载失败，请重新打开 TriAI'
}
const root = createRoot(document.getElementById('root')!, {
  // PageBoundary records a redacted diagnostic for caught errors.
  onCaughtError: () => {},
  onUncaughtError: fail,
  onRecoverableError: error => { diagnose(error) },
})
void entry.then(Entry => root.render(<StrictMode><Entry /></StrictMode>)).catch(fail)
