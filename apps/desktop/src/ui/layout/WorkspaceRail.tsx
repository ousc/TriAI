import {useLayoutEffect,useRef,useState} from 'react'

const storage='triai.workspace.navigation'
type Preference={width?:number; compact?:boolean}
function load():Preference {
  try {
    const value=JSON.parse(localStorage.getItem(storage) ?? '{}')
    return {
      width:Number.isInteger(value?.width) && value.width>=166 && value.width<=400 ? value.width : undefined,
      compact:typeof value?.compact==='boolean' ? value.compact : undefined,
    }
  }catch{return {}}
}
export function useWorkspaceRail(repository:string){
  const [workspace,setPref]=useState(load)
  // A reader can temporarily reveal or resize workspace navigation without
  // replacing the user's normal layout on return to the catalog.
  const [reader,setReader]=useState<{repository:string;pref:Preference}>()
  useLayoutEffect(()=>{setReader(undefined)},[repository])
  const pref:Preference=repository
    ? reader?.repository===repository ? reader.pref : {width:workspace.width,compact:true}
    : workspace
  const [narrow,setNarrow]=useState(()=>window.matchMedia?.('(max-width:950px)').matches ?? false)
  useLayoutEffect(()=>{
    const media=window.matchMedia?.('(max-width:950px)')
    if(!media)return
    const update=()=>setNarrow(media.matches)
    media.addEventListener?.('change',update)
    return ()=>media.removeEventListener?.('change',update)
  },[])
  function change(next:Preference){
    if(repository){setReader({repository,pref:next});return}
    setPref(next)
    try{localStorage.setItem(storage,JSON.stringify(next))}catch{/* Private windows may disable persistence. */}
  }
  const compact=pref.compact ?? narrow
  return {compact,width:pref.width,change,toggle:()=>change({...pref,compact:!compact})}
}

type Rail=ReturnType<typeof useWorkspaceRail>
export function WorkspaceRail({rail,browser}:{rail:Rail;browser:boolean}){
  const handle=useRef<HTMLDivElement>(null)
  const drag=useRef<{id:number;x:number;width:number;next?:number}|undefined>(undefined)
  const min=browser?166:212
  const max=()=>Math.min(400,Math.floor(window.innerWidth*.36))
  const clamp=(n:number)=>Math.max(min,Math.min(max(),Math.round(n)))
  function apply(width?:number){
    const shell=handle.current?.closest<HTMLElement>('main.workspace-shell')
    if(width===undefined)shell?.style.removeProperty('--workspace-navigation')
    else shell?.style.setProperty('--workspace-navigation',Math.min(400,Math.max(min,width))+'px')
  }
  useLayoutEffect(()=>{
    const separator=handle.current
    const aside=separator?.parentElement
    if(!separator || !aside)return
    apply(rail.width)
    const measure=()=>{
      separator.setAttribute('aria-valuenow',String(aside.offsetWidth))
      separator.setAttribute('aria-valuemax',String(max()))
    }
    measure()
    const observer=typeof ResizeObserver!=='undefined'?new ResizeObserver(measure):undefined
    observer?.observe(aside)
    window.addEventListener('resize',measure)
    return ()=>{
      observer?.disconnect()
      window.removeEventListener('resize',measure)
      separator.closest<HTMLElement>('main.workspace-shell')?.style.removeProperty('--workspace-navigation')
    }
  },[rail.width,rail.compact,min])
  function reset(){rail.change({compact:false})}
  function cancel(){
    if(!drag.current)return
    drag.current=undefined
    apply(rail.width)
    handle.current?.removeAttribute('data-dragging')
    handle.current?.removeAttribute('data-expand')
  }
  return <div className="workspace-rail-resize" role="separator" ref={handle} tabIndex={0}
    aria-label="调整工作区侧栏宽度" aria-orientation="vertical" aria-controls="preview-side" aria-valuemin={70}
    onPointerDown={e=>{
      if(!e.isPrimary||e.button!==0)return
      e.preventDefault()
      e.currentTarget.setPointerCapture(e.pointerId)
      e.currentTarget.setAttribute('data-dragging','')
      drag.current={id:e.pointerId,x:e.clientX,width:e.currentTarget.parentElement!.offsetWidth}
    }}
    onPointerMove={e=>{
      const start=drag.current
      if(!start || start.id!==e.pointerId)return
      const delta=e.clientX-start.x
      if(Math.abs(delta)<3 && start.next===undefined)return
      start.next=start.width+delta
      if(rail.compact)e.currentTarget.toggleAttribute('data-expand',start.next>=118)
      if(!rail.compact || start.next>=118)apply(clamp(start.next))
    }}
    onPointerUp={e=>{
      const start=drag.current
      if(!start || start.id!==e.pointerId)return
      drag.current=undefined
      e.currentTarget.removeAttribute('data-dragging')
      e.currentTarget.removeAttribute('data-expand')
      if(start.next===undefined)return
      if(start.next<118){
        apply(rail.width)
        if(!rail.compact)rail.toggle()
      }else rail.change({compact:false,width:clamp(start.next)})
    }}
    onPointerCancel={cancel} onLostPointerCapture={cancel} onDoubleClick={reset}
    onKeyDown={e=>{
      switch(e.key){
        case 'Enter':rail.toggle();break
        case 'Home':reset();break
        case 'End':rail.change({compact:false,width:max()});break
        case 'ArrowLeft':
        case 'ArrowRight':{
          const width=e.currentTarget.parentElement!.offsetWidth
          if(e.key==='ArrowLeft' && width<=min){if(!rail.compact)rail.toggle()}
          else if(rail.compact)rail.toggle()
          else rail.change({compact:false,width:clamp(width+(e.key==='ArrowLeft'?-1:1)*(e.shiftKey?32:8))})
          break
        }
        default:return
      }
      e.preventDefault()
      e.stopPropagation()
    }}/>
}
