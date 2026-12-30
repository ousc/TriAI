import {Button as UiButton} from '../../components/ui/Button'
import {useId,type ComponentProps,type KeyboardEvent,type ReactNode} from 'react'
import {ChevronDown,ChevronRight,CornerLeftUp,MoveRight} from 'lucide-react'
import type {Outputs} from '../../api/contracts'
import {composing} from '../../navigation/keyboard'

export type DirectCall=Outputs['calls']['items'][number]
export type Ancestor={symbol:string;anchor:string}
type Props={
  row:DirectCall;description:string;ancestors:Ancestor[];next:string
  expanded:boolean;toggle:()=>void
  trace:ComponentProps<'button'>;follow:()=>void;honey:ReactNode
  children:(anchor:string)=>ReactNode
}

export function CallBranchRow({row,description,ancestors,next,expanded,toggle,trace,follow,honey,children}:Props){
  const anchor=useId()
  const panel=useId()
  // Only the current path counts. The same callee in a sibling branch is
  // another occurrence, even if the caller and evidence handle are shared.
  const loop=ancestors.find(parent=>parent.symbol===next)
  const shown=!loop&&expanded
  const go=(parent:Ancestor)=>document.getElementById(parent.anchor)?.focus()
  const activate=()=>loop?go(loop):toggle()
  function key(event:KeyboardEvent<HTMLButtonElement>){
    if(composing(event.nativeEvent)){
      if(event.key==='Enter'||event.key===' ')event.preventDefault()
      return
    }
    if(event.altKey||event.metaKey||event.ctrlKey||event.shiftKey)return
    const button=event.currentTarget
    if(event.key==='ArrowLeft'){
      if(shown)toggle()
      else go(ancestors[ancestors.length-1])
    }else if(event.key==='ArrowRight'){
      if(!shown)activate()
      else document.getElementById(panel)?.querySelector<HTMLButtonElement>('[data-branch-anchor]')?.focus()
    }else if(event.key==='ArrowUp'||event.key==='ArrowDown'){
      const buttons=Array.from(document.querySelectorAll<HTMLButtonElement>('[data-branch-anchor]'))
        .filter(node=>node.dataset.branchAnchor===ancestors[0].anchor)
      const index=buttons.indexOf(button)
      buttons[index+(event.key==='ArrowUp'?-1:1)]?.focus()
    }else return
    event.preventDefault()
  }
  return <>
    <p id={description}>{row.caller+' → '+row.callee+(row.site?' '+row.site:'')}</p>
    <UiButton type="button" id={anchor} data-branch-anchor={ancestors[0].anchor}
      aria-describedby={description} aria-controls={loop?.anchor??(shown?panel:undefined)}
      aria-expanded={loop?undefined:shown} aria-label={loop?'递归至 '+next:(shown?'折叠 ':'展开 ')+next}
      onKeyDown={key} onClick={activate}>
      {loop?<><CornerLeftUp aria-hidden/>递归至 {next}</>:shown?
        <><ChevronDown aria-hidden/>折叠</>:<><ChevronRight aria-hidden/>展开</>}
    </UiButton>
    {!loop&&<UiButton {...trace} onClick={follow}><MoveRight aria-hidden/>继续追踪</UiButton>}
    {honey}
    {shown&&<div id={panel} style={{flex:'1 1 100%',minWidth:0,
      marginInlineStart:ancestors.length<=4?'var(--space-sm)':'calc(-1 * var(--space-sm))',
      marginInlineEnd:'calc(-1 * var(--space-sm))',borderInlineStart:'1px solid var(--line)'}}>
      {children(anchor)}
    </div>}
  </>
}
