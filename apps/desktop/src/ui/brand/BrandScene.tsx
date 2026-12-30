import {Button as UiButton} from '../../components/ui/Button'
import {useLayoutEffect, useRef, useState, useSyncExternalStore, type CSSProperties} from 'react'
import {BrandArt, type BrandVariant} from './BrandArt'
import './brand.css'

export type BrandSceneProps = {
  variant?: BrandVariant
  label?: string
  className?: string
  style?: CSSProperties
  /** External pause preserves the animation position and any manual pause. */
  paused?: boolean
  /** Render the composed still without controls or observers. */
  staticFrame?: boolean
  controls?: boolean
}

const preference='(prefers-reduced-motion: reduce)'
const introduced=new WeakSet<Document>()
const alwaysStill=()=>true
const noSubscription=()=>()=>{}
const reduced=()=>document.documentElement.hasAttribute('data-reduce-motion')||
  !!window.matchMedia?.(preference)?.matches

function subscribe(notify:()=>void) {
  const media=window.matchMedia?.(preference)
  media?.addEventListener?.('change',notify)
  const root=new MutationObserver(notify)
  root.observe(document.documentElement,{attributes:true,attributeFilter:['data-reduce-motion']})
  return ()=>{
    root.disconnect()
    media?.removeEventListener?.('change',notify)
  }
}

export function BrandScene(props:BrandSceneProps) {
  return <Scene key={props.variant??'welcome'} {...props}/>
}

function Scene({variant='welcome', className='', style, paused=false, staticFrame=false,
  controls=variant==='welcome', label=variant==='welcome' ? 'TriAI · 金月下，三位宁芙围拢在一滴蜜旁' : '',
}:BrandSceneProps) {
  const root=useRef<HTMLSpanElement>(null)
  const [stopped,setStopped]=useState(false)
  const [suspended,setSuspended]=useState(true)
  const [away,setAway]=useState(false)
  const [finished,setFinished]=useState(()=>variant==='welcome'&&typeof document!=='undefined'&&introduced.has(document))
  const still=useSyncExternalStore(staticFrame?noSubscription:subscribe,staticFrame?alwaysStill:reduced,alwaysStill)
  const motion=still || finished ? 'static' : paused || stopped || away || suspended ? 'paused' : 'running'
  useLayoutEffect(()=>{
    // A hidden or explicitly static instance does not spend the first welcome.
    // Once started, revisiting Overview requires an explicit replay.
    if(variant!=='welcome'||staticFrame)return
    if(motion==='running')introduced.add(document)
    if(still)setFinished(true)
  },[variant,motion,still,staticFrame])
  useLayoutEffect(()=>{
    if(staticFrame)return
    // A pause may span pagehide. Resuming controls before pageshow must
    // never restart activity in a document parked in the back-forward cache.
    const hide=()=>setAway(true)
    const show=()=>setAway(false)
    window.addEventListener('pagehide',hide)
    window.addEventListener('pageshow',show)
    return ()=>{
      window.removeEventListener('pagehide',hide)
      window.removeEventListener('pageshow',show)
    }
  },[staticFrame])
  useLayoutEffect(()=>{
    const node=root.current
    if(!node || still || finished || paused || stopped)return
    let active=true
    let focused=document.hasFocus()
    let inView=typeof IntersectionObserver==='undefined'
    const update=()=>{if(active)setSuspended(!focused || document.hidden || !inView)}
    const blur=()=>{focused=false;update()}
    const focus=()=>{focused=true;update()}
    const show=()=>{focused=document.hasFocus();update()}
    const observer=inView ? undefined : new IntersectionObserver(entries=>{
      const entry=entries.at(-1)
      if(!entry)return
      inView=entry.isIntersecting
      update()
    })
    observer?.observe(node)
    window.addEventListener('blur',blur)
    window.addEventListener('focus',focus)
    window.addEventListener('pageshow',show)
    document.addEventListener('visibilitychange',update)
    update()
    return ()=>{
      active=false
      observer?.disconnect()
      window.removeEventListener('blur',blur)
      window.removeEventListener('focus',focus)
      window.removeEventListener('pageshow',show)
      document.removeEventListener('visibilitychange',update)
    }
  },[still,finished,paused,stopped])

  const action=stopped || finished ? '播放品牌动画' : '暂停品牌动画'
  return <span ref={root} className={`tri-scene tri-scene-${variant} ${className}`} style={style} data-motion={motion}>
    <span className="tri-scene-image" role={label?'img':undefined} aria-label={label || undefined} aria-hidden={!label || undefined}
      onAnimationEnd={event=>{
        if(still||finished)return
        const intro=variant==='welcome' && event.target===event.currentTarget && event.animationName==='tri-intro'
        const accent=(variant==='honey'||variant==='mark') && event.animationName==='tri-pulse'
        if(intro||accent)setFinished(true)
      }}>
      <BrandArt variant={variant}/>
    </span>
    {controls && !still && !paused && <UiButton type="button" className="tri-scene-toggle"
      aria-label={action} title={action} onClick={()=>{setStopped(!finished&&!stopped);setFinished(false)}}>
      <svg viewBox="0 0 16 16" fill="currentColor" aria-hidden="true">
        <path d={stopped||finished?'M4 2L14 8L4 14Z':'M3 2H6V14H3ZM10 2H13V14H10Z'}/>
      </svg>
    </UiButton>}
  </span>
}
