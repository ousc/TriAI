import * as Collapsible from '@radix-ui/react-collapsible'
import {ChevronRight} from 'lucide-react'
import {useState, type ReactNode} from 'react'
import './disclosure.css'

type Props = {
  label: ReactNode
  children: ReactNode
  title?: string
  className?: string
  open?: boolean
  defaultOpen?: boolean
  onOpenChange?: (open:boolean)=>void
  lazy?: boolean
}

export function Disclosure({label,children,title,className,open,defaultOpen=false,onOpenChange,lazy=false}:Props) {
  const [local,setLocal]=useState(defaultOpen)
  const expanded=open??local
  return <Collapsible.Root className={className} data-disclosure="" open={expanded}
    onOpenChange={next=>{
      if(open===undefined)setLocal(next)
      onOpenChange?.(next)
    }}>
    <Collapsible.Trigger type="button" title={title} className="disclosure-trigger">
      <ChevronRight className="disclosure-marker" aria-hidden size={15}/>{label}
    </Collapsible.Trigger>
    {/* Preserve edits and loaded pages while folded. Lazy readers instead retire their cursors. */}
    <Collapsible.Content className="disclosure-content" forceMount={lazy?undefined:true} hidden={!expanded}>
      {children}
    </Collapsible.Content>
  </Collapsible.Root>
}
