import type {Service} from './contracts'

export const actions={search:'搜索代码',calls:'追踪调用链',references:'查找引用',trace:'追溯链路',impact:'分析影响',query:'查询关系',explain:'查看蜜'}
export const clients={codex:'Codex',claude:'Claude Code',cursor:'Cursor',mcp:'MCP'}
export type AgentEvent={
  session:string;id:string;op:keyof typeof actions;client:keyof typeof clients
  release:string;phase:'start'|'done'|'failed'|'cancelled';ms:number
}
type Row=AgentEvent&{key:string;at:number}
type Internals={
  invoke:(command:string,args:unknown)=>Promise<number>
  transformCallback:(cb:(value:{payload:unknown})=>void)=>number
  unregisterCallback?:(cb:number)=>void
}
const valid=(x:unknown):x is AgentEvent=>{
  if(!x||typeof x!=='object')return false
  const e=x as AgentEvent
  return typeof e.client==='string'&&Object.hasOwn(clients,e.client)&&typeof e.op==='string'&&Object.hasOwn(actions,e.op)
    &&typeof e.session==='string'&&/^\d{1,20}$/.test(e.session)&&typeof e.id==='string'&&/^\d{1,20}$/.test(e.id)
    &&typeof e.release==='string'&&e.release.length>0&&e.release.length<=256
    &&Number.isSafeInteger(e.ms)&&e.ms>=0&&e.ms<=3600000&&['start','done','failed','cancelled'].includes(e.phase)
}

export function makeActivity(){
  const listeners=new Set<()=>void>()
  let data:Row[]=[]
  const emit=()=>listeners.forEach(listener=>listener())
  return {
    subscribe(listener:()=>void){listeners.add(listener);return ()=>{listeners.delete(listener)}},
    read:()=>data,
    clear(){data=[];emit()},
    accept(value:unknown){
      if(!valid(value))return
      const {release,id,session,client,op,phase,ms}=value
      const key=[release,session,id].join('/')
      const old=data.find(row=>row.key===key)
      if(old&&(old.phase!=='start'||phase==='start'||old.client!==client||old.op!==op))return
      const at=Date.now()
      data=[{release,id,session,client,op,phase,ms,key,at},...data.filter(row=>row!==old)].slice(0,48)
      emit()
    },
  }
}
const feeds=new WeakMap<Service,ReturnType<typeof makeActivity>>()
export const activityOf=(service:Service)=>feeds.get(service)
export function listenToAgents(service:Service,grant:AbortSignal,connected:()=>boolean){
  const ipc=(window as Window&{__TAURI_INTERNALS__?:Internals}).__TAURI_INTERNALS__
  if(!ipc?.transformCallback||!ipc.invoke||grant.aborted)return
  const store=makeActivity()
  const event='triai-mcp-activity'
  const handler=ipc.transformCallback(message=>{
    if(!grant.aborted&&connected())store.accept(message?.payload)
  })
  feeds.set(service,store)
  const subscription=ipc.invoke('plugin:event|listen',{event,target:{kind:'WebviewWindow',label:'main'},handler})
  const dispose=()=>{feeds.delete(service);store.clear();ipc.unregisterCallback?.(handler)}
  void subscription.catch(dispose)
  grant.addEventListener('abort',()=>{
    dispose()
    void subscription.then(eventId=>ipc.invoke('plugin:event|unlisten',{event,eventId})).catch(()=>{})
  },{once:true})
}
