import {useEffect,useRef,useState,useSyncExternalStore} from 'react'
import {History,Plug,X} from 'lucide-react'

import HelpfulRating,{type QueryFeedback} from '@/components/kokonutui/helpful-rating'
import NotificationStack from '../../components/kokonutui/notification-stack'
import {actions,activityOf,clients,type AgentEvent} from '../../api/activity'
import {Button} from '@/preview/ui/button'
import {Modal} from '../../components/ui/Modal'
import {CodexMark,ClaudeMark} from '../../ui/clients/marks'
const symbols={codex:CodexMark,claude:ClaudeMark,cursor:Plug,mcp:Plug}
const status={start:'查询中',done:'已返回',failed:'失败',cancelled:'已取消'} as const
type Store=NonNullable<ReturnType<typeof activityOf>>

// The activity store drops rows on eviction, disconnect or grant revocation.
// Key by the actual row, so a later session reusing the same id cannot see it.
const feedback = new WeakMap<AgentEvent, QueryFeedback>()

export function ActivityFeed({store,release}:{store:Store;release:string}){
  const rows=useSyncExternalStore(store.subscribe,store.read)
  const [now,tick]=useState(Date.now)
  const [hidden,hide]=useState<string[]>([])
  const [paused,pause]=useState(false)
  const expiry=(row:typeof rows[number])=>row.at+(row.phase==='start'?35000:20000)
  useEffect(()=>{
    if(paused)return
    const next=rows.map(expiry).filter(t=>t>now)
    if(!next.length)return
    const timeout=setTimeout(()=>tick(Date.now()),Math.max(5,Math.min(...next)-Date.now()+5))
    return ()=>clearTimeout(timeout)
  },[rows,now,paused])
  const current=rows.filter(row=>row.release===release&&row.client!=='cursor')
  const [history,showHistory]=useState(false)
  const [ratingKey,selectRating]=useState<string>()
  const selected=current.find(row=>row.key===ratingKey&&row.phase==='done')
  const trigger=useRef<HTMLButtonElement>(null)
  const close=()=>{showHistory(false);selectRating(undefined);trigger.current?.focus()}
  const visible=current.filter(row=>expiry(row)>(paused?now:Date.now())&&!hidden.includes(row.key))
  const items=visible.slice(0,3).map(row=>{
    const Icon=symbols[row.client]
    return {id:row.key,app:clients[row.client],title:clients[row.client]+' · '+actions[row.op],
      body:release+' · '+status[row.phase],time:row.phase==='start'?'进行中':row.ms+' ms',
      icon:<span className="logo"><Icon size={19}/></span>}
  })
  return <div className="live live-query" aria-label="Agent 实时查询" role="region"
    onMouseEnter={()=>{tick(Date.now());pause(true)}} onMouseLeave={()=>{pause(false);tick(Date.now())}}>
    <NotificationStack className="liveStack" notifications={items}
      onInspect={key=>{selectRating(key);showHistory(true)}}
      onDismiss={id=>hide(ids=>[id,...ids].slice(0,48))}/>
    <Button variant="ghost" size="sm" ref={trigger} aria-haspopup="dialog" onClick={()=>{pause(false);tick(Date.now());showHistory(true)}}>
      <History/>查询记录
    </Button>
    {history&&<Modal className="home-history" title="查询记录" close={close} dismissOutside>
      <div className="home-heading"><h2>查询记录</h2><Button variant="ghost" size="sm" aria-label="关闭" onClick={close}><X/></Button></div>
      <p className="home-muted">当前版本 · {release}</p>
      {selected?<div className="home-rating">
        <Button variant="ghost" size="sm" onClick={()=>selectRating(undefined)}>返回记录</Button>
        <p>{clients[selected.client]} · {actions[selected.op]} · {new Date(selected.at).toLocaleTimeString()} · {selected.ms} ms</p>
        <HelpfulRating key={selected.key} initialFeedback={feedback.get(selected)}
          onSubmit={value=>feedback.set(selected,value)}/>
      </div>:current.length?<ol>{current.map(row=><li key={row.key}>
        <time>{new Date(row.at).toLocaleTimeString()}</time><strong>{clients[row.client]}</strong>
        <span>{actions[row.op]}</span>
        <span>{row.phase==='start'&&expiry(row)<=now?'未收到结果':status[row.phase]}</span>
        <span>{row.phase!=='start'&&row.ms+' ms'}</span>
        {row.phase==='done'&&<Button variant="ghost" size="sm" onClick={()=>selectRating(row.key)}>
          {feedback.has(row)?'查看评价':'评价'}
        </Button>}
      </li>)}</ol>:<p>暂无查询记录</p>}
    </Modal>}
  </div>
}
