import {createContext,useContext,useState} from 'react'
import {Sparkles} from 'lucide-react'
import {Button} from '../../components/ui/Button'
import {Modal} from '../../components/ui/Modal'
import type {Session} from '../pulls/client'
import {Chat} from './Chat'

export const AssistantSession=createContext<Session|undefined>(undefined)
export function Ask({label,prompt}:{label:string;prompt:string}){
 const session=useContext(AssistantSession)
 const [draft,setDraft]=useState('')
 return <>
   <Button onClick={()=>setDraft(prompt)}><Sparkles size={15}/>{label}</Button>
   {draft&&<Modal title={label} className="ask-window" close={()=>setDraft('')}>
     <Chat session={session} initialPrompt={draft} compact/>
     <Button onClick={()=>setDraft('')}>关闭</Button>
   </Modal>}
 </>
}
