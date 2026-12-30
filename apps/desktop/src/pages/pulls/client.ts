import {workspaceBrowser} from '@/api/workspaceBrowser'
import type {nativeSession} from '../../api/native'
export type Session=ReturnType<typeof nativeSession>
export type Provider='github'|'gitcode'
export function invoke<T>(op:'triai_pulls'|'triai_remote',args:object):Promise<T>{
 const bridge=(window as Window & {__TAURI_INTERNALS__?:{invoke:<T>(op:string,args:object)=>Promise<T>}}).__TAURI_INTERNALS__
 return bridge?bridge.invoke<T>(op,args):Promise.reject('UNAVAILABLE')
}
export async function api<T>(provider:Provider,op:string,params:object={}):Promise<T>{
 if(workspaceBrowser){
  let response:Response
  try{
   response=await fetch('/__triai/pulls',{
    method:'POST',credentials:'same-origin',redirect:'error',cache:'no-store',
    headers:{'Content-Type':'application/json','x-triai-dev':'1'},
    body:JSON.stringify({provider,op,params}),
   })
  }catch{throw 'IO'}
  const data:unknown=await response.json().catch(()=>null)
  if(data&&typeof data==='object'){
   if('error' in data&&typeof data.error==='string')throw data.error
   if(response.ok&&'result' in data)return data.result as T
  }
  throw response.ok?'FORMAT':'UNAVAILABLE'
 }
 return invoke<T>('triai_pulls',{provider,op,params})
}
export function errorLabel(error:unknown){
 const messages:Record<string,string>={PERMISSION:'请联系管理员开通代码托管权限',FORBIDDEN:'来源未获授权',BUSY:'已有授权请求',POPUP:'请允许打开授权窗口',UNAVAILABLE:'代码托管服务未连接',TIMEOUT:'连接超时',RATE:'请求过多，请稍后刷新',DENIED:'权限不足或请求受限',AUTH:'请重新登录或检查 Token',EXPIRED:'授权已过期，请重新登录',CLIENT:'请检查 OAuth Client ID',PORT:'授权回调端口被占用',IO:'无法连接代码托管服务',VAULT:'系统凭据库不可用',ABSENT:'未找到资源',STALE:'提交已更新，请刷新',MISSING_TOOL:'缺少系统工具',CANCELLED:'已取消',FORMAT:'响应格式不匹配',BAD_FRAME:'请检查请求参数',NO_RELEASE:'没有可查询的发布',CLOSED:'远程连接中断'}
 return messages[String(error)]||'请求失败'
}
export type Changed={path:string;previous:string;patch:string;status:string}
