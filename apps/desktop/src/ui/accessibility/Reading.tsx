import {Button as UiButton} from '../../components/ui/Button'
import {useEffect,useId,useState,type ReactNode} from 'react'

// Every update replaces the single live region. Equal text needs no new
// announcement, even when parents rerender on a service heartbeat.
export function Announcement({text}:{text:string}) {
  const [message,setMessage]=useState('')
  useEffect(()=>{setMessage(text)},[text])
  return <span className="visually-hidden" aria-live="polite" aria-atomic="true">{message}</span>
}

// Keep the same live node during pagination. The loading and error notices
// speak independently; a repeated page with no new rows stays silent.
export function ResultAnnouncement({count,label='查询结果'}:{count:number;label?:string}) {
  return <Announcement text={count ? label+'已显示 '+count+' 条' : ''}/>
}

export function TextAlternative({label,children}:{label:string;children:ReactNode}) {
  const [expanded,show]=useState(false)
  const id=useId()
  return <div>
    <UiButton type="button" aria-expanded={expanded} aria-controls={expanded?id:undefined} onClick={()=>show(!expanded)}>{label}</UiButton>
    {expanded && <div id={id} role="region" aria-label={label}>{children}</div>}
  </div>
}
