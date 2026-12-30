import {useSyncExternalStore} from 'react'
import {Approval} from './Approval'
import {sourceActions,runSource} from './sourceActions'
import {pullActions,runPull} from './pullActions'
import {taskActions,runTask} from './taskActions'
import {rebuildPublished,extensionPicker} from '../../api/setup'
import {localModel,saveModel} from './model'
import {repoActions} from './repoActions'
import {navigate,type Route} from '../../navigation/routes'
import type {Session} from '../pulls/client'
import {runRepo} from './repoActions'
import {runSettings} from './settingsActions'
import skill from '../../../../../integrations/skills/triai/SKILL.md?raw'

const actions:Record<string,string> = {
 'source.search':'检索章节与实现','source.discover':'查找选区关联','source.targets':'查看可用版本','source.inspect':'核对关联原文','source.relate':'保存跨仓证据','source.relations':'回读跨仓证据',
 ...sourceActions,...pullActions,...taskActions,
 ...Object.fromEntries(Object.entries(repoActions).map(([key,v])=>[key,v.label])),
 'task.rebuild':'按原提交全量重建索引','settings.model':'本机模型配置','assistant.providers':'助手可用性','connection.status':'连接状态',
 capabilities:'可用工具',navigate:'打开页面',query:'查询知识库',
 'repository.list':'列出仓库','repository.branches':'查询分支','repository.add':'添加仓库并构建索引',
 'repository.update':'更新跟踪分支','repository.remove':'从工作区移出仓库','repository.sync':'同步仓库',
 'schedule.list':'查看同步计划','schedule.update':'更新同步计划','schedule.remove':'停用同步计划',
 'settings.get':'读取偏好','settings.update':'修改偏好'
}
const pages = ['overview','repositories','pulls','integrations','settings','search'] as const
const writes = new Set([...Object.keys(sourceActions),...Object.keys(pullActions).filter(k=>k!=='pull.catalog'),
 'task.rebuild','task.retry','task.cancel','repository.import','repository.scan','repository.export','repository.retry','repository.add','repository.update','repository.remove','repository.sync','settings.update','schedule.update','schedule.remove'])
export const desktopTool={type:'function',function:{name:'triai_desktop',description:'通过 TriAI 桌面执行当前用户明确要求的操作。写操作需要用户批准，拒绝后不得重试。',parameters:{type:'object',required:['action','args'],properties:{action:{type:'string',enum:Object.keys(actions)},args:{type:'object'}},additionalProperties:false}}}
export const skillText=skill
type Request={action:keyof typeof actions;args:Record<string,unknown>;finish:(value:boolean)=>void}
let pending:Request|undefined
const listeners=new Set<()=>void>()
function subscribe(listener:()=>void){listeners.add(listener);return ()=>{listeners.delete(listener)}}
const notify=()=>listeners.forEach(listener=>listener())
export function DesktopApproval(){
 const req=useSyncExternalStore(subscribe,()=>pending)
 return req?<Approval title={actions[req.action]} detail={JSON.stringify(req.args,null,2)} finish={req.finish}/>:null
}
export function approved(action:keyof typeof actions,args:Record<string,unknown>,signal:AbortSignal){
 if(signal.aborted||pending)return Promise.resolve(false)
 return new Promise<boolean>(resolve=>{
  const stop=()=>request.finish(false)
  const request:Request={action,args,finish(choice){
   if(pending!==request)return
   signal.removeEventListener('abort',stop)
   pending=undefined
   notify()
   resolve(choice&&!signal.aborted)
  }}
  pending=request
  signal.addEventListener('abort',stop,{once:true})
  notify()
 })
}
export async function executeDesktop({action,args}:{action:string;args:Record<string,unknown>},session:Session|undefined,signal:AbortSignal,trusted=false):Promise<unknown>{
 signal.throwIfAborted()
 const remote=!!session?.remote
 const enabled=Object.keys(actions).filter(key=>{
  if(remote&&/^(repository|schedule|task|pull|source)\./.test(key))return false
  if(key==='query')return !!session
  if(key==='task.rebuild'||key==='repository.remove')return !!session&&!!extensionPicker()
  if(key.startsWith('task.'))return !!session?.management?.task
  if(key.startsWith('source.')||key.startsWith('schedule.')||key==='repository.sync'||key==='repository.update')return !!session?.management
  return true
 })
 if(!enabled.includes(action))return {error:'当前工作区不支持该操作'}
 const destinations:readonly string[]=remote?['overview','settings','search']:session?pages:pages.slice(0,5)
 if(action==='capabilities')return {actions:enabled,pages:destinations}
 const body=JSON.stringify(args)
 if(body.length>4096||/[\u202a-\u202e\u2066-\u2069]/u.test(body)||/\b(password|token|secret|api[_-]?key)\b"\s*:/i.test(body))return {error:'参数无效'}
 if(action==='navigate'){
  const page=args.page as Route['page']
  if(!destinations.includes(page))return {error:'页面不可用'}
  if(session)navigate({page})
  else window.dispatchEvent(new CustomEvent('triai:startup-page',{detail:page}))
  return {page}
 }
 // Trust is per request. Always reconfirm exports, destructive changes, credentials and settings.
 const preapproved=trusted&&['task.rebuild','task.retry','repository.retry','repository.sync','repository.update','schedule.update'].includes(action)
 if(!preapproved&&(writes.has(action)||action==='settings.model'&&Object.keys(args).length>0)&&!(await approved(action as keyof typeof actions,args,signal)))return {error:'操作已取消，禁止重试'}
 signal.throwIfAborted()
 if(session&&(session.grant.aborted||session.status()!=='connected'))return {error:'工作区已断开'}
 if(action==='connection.status')return {mode:remote?'remote':'local',status:session?.status()??'unconnected'}
 if(action==='assistant.providers'){
   const host=(window as Window & {__TAURI_INTERNALS__?:{invoke:(op:string,p:object)=>Promise<{codex:boolean;claude:boolean}>}}).__TAURI_INTERNALS__
   const a=await host?.invoke('triai_acp',{op:'detect',id:'detect',params:{}})
   return {builtin:!!localModel(),codex:!!a?.codex,claude:!!a?.claude}
 }
 if(action==='settings.model'){
   if(!Object.keys(args).length)return localModel()??{configured:false}
   if(typeof args.model!=='string'||typeof args.port!=='number'||Object.keys(args).length!==2)return {error:'参数无效'}
   saveModel(args.port,args.model)
   return {saved:true}
 }
 if(action==='task.rebuild'){
   if(Object.keys(args).length)return {error:'无需参数'}
   const result=await rebuildPublished()
   return {...result,restartRequired:true}
 }
 if(action.startsWith('source.'))return runSource(action,args,session,signal)
 if(action.startsWith('pull.'))return runPull(action,args,session,signal)
 if(action.startsWith('task.'))return runTask(action,args,session,signal)
 if(action.startsWith('repository.'))return runRepo(action,args,session,signal)
 if(action.startsWith('settings.')||action.startsWith('schedule.'))return runSettings(action,args,session,signal)
 return {error:'未知操作'}
}
