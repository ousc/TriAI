import {motion} from 'motion/react'
import {useRef,useState,useLayoutEffect,useSyncExternalStore,type CSSProperties} from 'react'
import {PanelLeftClose,PanelLeftOpen,PanelRightClose,PanelRightOpen} from 'lucide-react'
import {Button} from '@/preview/ui/button'
import './source-panels.css'

type Side='left'|'right'
const key='triai.source.panels.v1'
const clamp=(size:number)=>Math.round(Math.min(540,Math.max(135,size)))
type Layout={left?:number;right?:number;hideLeft:boolean}
function read():Layout{
  try{
    const p=JSON.parse(localStorage.getItem(key)??'{}')
    return {
      left:Number.isFinite(p.left)?clamp(p.left):undefined,
      right:Number.isFinite(p.right)?clamp(p.right):undefined,
      hideLeft:p.hideLeft===true,
    }
  }catch{return {hideLeft:false}}
}

function subscribe(resize:()=>void){
  window.addEventListener('resize',resize)
  return ()=>window.removeEventListener('resize',resize)
}
const mode=()=>window.innerWidth<1024?'drawer':window.innerWidth<1350?'single':'both'

export function useSourcePanels(site?:object,current?:string){
  const view=useSyncExternalStore(subscribe,mode,()=> 'both' as const)
  const drawer=view==='drawer'
  const [files,setFiles]=useState(false)
  const [right,setRight]=useState(!!site)
  const suppress=useRef(false)
  const previous=useRef(current)
  const hideRight=!right
  function closeDrawer(){
    if(!drawer)return
    suppress.current=true
    setFiles(false)
    setRight(false)
  }
  function showRight(){
    suppress.current=false
    setFiles(false)
    setRight(true)
  }
  useLayoutEffect(()=>{
    if(!drawer){setFiles(false);suppress.current=false}
  },[drawer])
  useLayoutEffect(()=>{
    if(site&&!suppress.current)showRight()
    else if(current!==previous.current)setRight(false)
    previous.current=current
  },[site,current])
  const [layout,set]=useState(read)
  const root=useRef<HTMLDivElement>(null)
  const hideLeft=drawer?!files:layout.hideLeft||(view==='single'&&right)
  useLayoutEffect(()=>{
    if(!drawer||(!files&&!right)||!root.current)return
    const pages=root.current.querySelector<HTMLElement>(':scope > .file-view > .pages')
    if(pages)pages.inert=true
    function escape(event:KeyboardEvent){
      if(event.key!=='Escape'||event.defaultPrevented)return
      event.preventDefault()
      suppress.current=true
      setFiles(false)
      setRight(false)
      root.current?.querySelector<HTMLButtonElement>(files?'.toggle-left':'.toggle-right')?.focus()
    }
    window.addEventListener('keydown',escape)
    return ()=>{
      if(pages)pages.inert=false
      window.removeEventListener('keydown',escape)
    }
  },[drawer,files,right,current])
  function toggleFiles(){
    if(drawer){
      suppress.current=true
      setRight(false)
      setFiles(!files)
      return
    }
    if(view==='single'&&right)setRight(false)
    save({hideLeft:!hideLeft})
  }
  function save(change:Partial<Layout>){
    const next={...layout,...change}
    set(next)
    try{localStorage.setItem(key,JSON.stringify(next))}catch{/* Keep this window's state. */}
  }
  function toggle(side:Side){
    const left=side==='left'
    const hidden=left?hideLeft:hideRight
    const Icon=left?(hidden?PanelLeftOpen:PanelLeftClose):(hidden?PanelRightOpen:PanelRightClose)
    const title=(hidden?'展开':'折叠')+(left?'文件树':'符号栏')
    return <Button type="button" size="icon" variant="ghost" className={'source-toggle toggle-'+side}
      aria-label={title} title={title} aria-expanded={!hidden}
      onClick={left?toggleFiles:hidden?showRight:()=>setRight(false)}><Icon/></Button>
  }
  function handle(side:Side){
    return <SourceDivider side={side} host={()=>root.current} value={layout[side]}
      save={size=>save({[side]:size})}/>
  }
  return {
    attributes:{
      ref:root,'data-files-hidden':hideLeft,'data-symbols-hidden':hideRight,'data-source-mode':view,
      style:{
        '--source-left':layout.left?layout.left+'px':undefined,
        '--source-right':layout.right?layout.right+'px':undefined,
      } as CSSProperties
    },
    toggle,handle,showRight,closeDrawer,closeRight:()=>setRight(false),
    backdrop:drawer&&(files||right)?<div aria-hidden="true" className="source-backdrop" onClick={closeDrawer}/>:null,
  }
}

function SourceDivider({side,host,value,save}:{
  side:Side;host:()=>HTMLElement|null;value?:number;save:(value?:number)=>void
}){
  const left=side==='left'
  const label=left?'文件树宽度':'符号栏宽度'
  const sign=left?1:-1
  const start=useRef(0)
  const width=()=>host()?.querySelector<HTMLElement>(left?':scope > .source-files':':scope > .source-usages')?.offsetWidth??0
  const size=(n:number)=>Math.min(clamp(n),Math.max(135,Math.floor((host()?.clientWidth??0)*(host()?.dataset.sourceMode==='drawer'?0.9:0.34))))
  function apply(n?:number){
    const el=host()
    if(!el)return
    if(n===undefined)el.style.removeProperty('--source-'+side)
    else el.style.setProperty('--source-'+side,n+'px')
  }
  function commit(n?:number){apply(n);save(n)}
  return <motion.div className={'source-divider divider-'+side}
    role="separator" tabIndex={0} aria-orientation="vertical" aria-label={label}
    title={label+' · 双击还原'} aria-valuenow={value??(left?272:320)} aria-valuemin={135} aria-valuemax={540}
    onPointerDown={()=>{start.current=width()}}
    onPan={(_,info)=>apply(size(start.current+sign*info.offset.x))}
    onPanEnd={(_,info)=>commit(size(start.current+sign*info.offset.x))}
    onDoubleClick={()=>commit()}
    onKeyDown={e=>{
      if(e.key==='Home'||e.key==='Enter')commit()
      else if(e.key==='ArrowLeft'||e.key==='ArrowRight'){
        commit(size(width()+sign*(e.key==='ArrowRight'?1:-1)*(e.shiftKey?32:8)))
      }else return
      e.preventDefault()
      e.stopPropagation()
    }}/>
}
