import * as Dialog from '@radix-ui/react-dialog'
import type {ReactNode, RefObject} from 'react'
import {composing} from '../../navigation/keyboard'
import './modal.css'

type Props = {
  title: string
  children: ReactNode
  close: ()=>void
  className?: string
  initialFocus?: RefObject<HTMLElement|null>
  composingText?: boolean
  dismissOutside?: boolean
}

// Callers mount the modal for the lifetime of the active grant. Their layout
// effects restore focus to the previous control or to a new route on navigation.
export function Modal({title,children,close,className,initialFocus,composingText,dismissOutside}:Props) {
  return <Dialog.Root open onOpenChange={open=>{if(!open)close()}}>
    <Dialog.Portal>
      <Dialog.Overlay className="workspace-overlay"/>
      <Dialog.Content className={['workspace-dialog',className].filter(Boolean).join(' ')}
        aria-modal="true" aria-describedby={undefined}
        onOpenAutoFocus={event=>{
          const node=initialFocus?.current
          if(node){event.preventDefault();node.focus()}
        }}
        onCloseAutoFocus={event=>event.preventDefault()}
        onEscapeKeyDown={event=>{if(composingText||composing(event))event.preventDefault()}}
        onInteractOutside={event=>{if(!dismissOutside)event.preventDefault()}}>
        <Dialog.Title asChild><span className="visually-hidden">{title}</span></Dialog.Title>
        {children}
      </Dialog.Content>
    </Dialog.Portal>
  </Dialog.Root>
}
