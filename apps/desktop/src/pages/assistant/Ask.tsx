import {createContext,useContext,useState} from 'react'
import {Sparkles} from 'lucide-react'
import {Button} from '../../components/ui/Button'
import {Modal} from '../../components/ui/Modal'
import type {Session} from '../pulls/client'
import {Chat} from './Chat'

export const AssistantSession=createContext<Session|undefined>(undefined)
export function Ask({label,prompt,attachment}:{label:string;prompt:string;attachment?:()=>File}){
 const session=useContext(AssistantSession)
 const [draft,setDraft]=useState<{text:string;file?:File}>()
 return <>
   <Button className="ask-source" title={label} aria-label={label} onClick={()=>setDraft({text:prompt,file:attachment?.()})}><Sparkles size={15}/>{label}</Button>
   {draft&&<Modal title={label} className="ask-window" close={()=>setDraft(undefined)}>
     <Chat session={session} initialPrompt={draft.text} initialFile={draft.file} compact/>
     <Button onClick={()=>setDraft(undefined)}>关闭</Button>
   </Modal>}
 </>
}
