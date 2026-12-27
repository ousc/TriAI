import {useLayoutEffect, useState} from 'react'
import './honeyPulse.css'

const preference='(prefers-reduced-motion: reduce)'
const reduced=()=>typeof document==='undefined' ||
  document.documentElement.hasAttribute('data-reduce-motion') ||
  !!window.matchMedia?.(preference)?.matches

// Mounted only with a validated result. Removing that result also removes its
// animation, without timers or a completion callback tied to another release.
export function HoneyPulse({active=true}:{active?:boolean}) {
  const [running,setRunning]=useState(()=>active && !reduced())
  useLayoutEffect(()=>{
    if(!running)return
    const media=window.matchMedia?.(preference)
    const stop=()=>{if(reduced())setRunning(false)}
    const observer=new MutationObserver(stop)
    observer.observe(document.documentElement,{attributes:true,attributeFilter:['data-reduce-motion']})
    media?.addEventListener?.('change',stop)
    stop()
    return ()=>{
      media?.removeEventListener?.('change',stop)
      observer.disconnect()
    }
  },[running])
  return <span aria-hidden="true" className="honey-locator" data-motion={running?'running':'static'}
    onAnimationEnd={()=>setRunning(false)}>
    <svg width="14" height="16" viewBox="0 0 14 16" fill="currentColor" focusable="false">
      <path d="M7 1C6 4.6 2.5 7.5 2.5 10.3a4.5 4.5 0 0 0 9 0C11.5 7.5 8 4.6 7 1Z"/>
      <path d="M4.6 10.5q.1 1.4 1.5 1.9" fill="none" stroke="var(--night)" strokeLinecap="round"/>
    </svg>
  </span>
}
