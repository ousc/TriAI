import {wire,unwrap} from './modelWire'
import type {TurnSettings} from './provider-state'
type ModelConfig={port:number;model:string}
const key='triai.local-model.v1'
function valid(config:ModelConfig){
  return Number.isInteger(config?.port)&&config.port>0&&config.port<=65535&&
    typeof config.model==='string'&&!!config.model.trim()&&new TextEncoder().encode(config.model).length<=256&&
    !/[\u0000-\u001f\u007f-\u009f]/.test(config.model)
}
export function localModel():ModelConfig|undefined{
  try{
    const value=JSON.parse(localStorage.getItem(key)??'null')
    if(valid(value))return {port:value.port,model:value.model}
  }catch{/* Storage may be disabled. Require explicit configuration. */}
}
export function saveModel(port:number,model:string){
  const config={port,model:model.trim()}
  if(!valid(config))throw Error('请填写有效的端口和模型名')
  try{localStorage.setItem(key,JSON.stringify(config))}
  catch{throw Error('本机设置无法保存')}
  window.dispatchEvent(new Event('triai:local-model'))
}
const errors:Record<string,string>={
  AUTH:'提供商拒绝了凭据',RATE:'请求过于频繁',BAD_FRAME:'请求格式错误',TIMEOUT:'模型在 120 秒内未完成响应',BUSY:'模型请求过多，请稍后重试',
  MODEL_HTTP:'模型服务拒绝了请求，请检查模型名和接口兼容性',
  LIMIT:'模型请求或响应超过 4 MiB',FORMAT:'模型响应缺少有效的对话消息',
  MISSING_TOOL:'无法启动系统 curl',UNAVAILABLE:'无法连接模型，请检查地址和网络',
}
export async function request(payload:Record<string,unknown>,signal:AbortSignal,settings?:TurnSettings):Promise<any>{
  signal.throwIfAborted()
  const config=localModel()
  if(!config&&!settings?.api)throw Error('请选择模型提供商')
  const params=settings?.api?wire(payload,settings):{...config,payload}
  const bridge=(window as Window & {__TAURI_INTERNALS__?:{invoke:(op:string,args:object)=>Promise<unknown>}}).__TAURI_INTERNALS__
  if(!bridge)throw Error('请在桌面客户端中使用本机模型')
  const id=Array.from(crypto.getRandomValues(new Uint8Array(16)),b=>b.toString(16).padStart(2,'0')).join('')
  function cancel(){void bridge?.invoke('triai_model',{op:'cancel',id,params:{}}).catch(()=>{})}
  signal.addEventListener('abort',cancel,{once:true})
  window.addEventListener('pagehide',cancel,{once:true})
  try{
    const result=await bridge.invoke('triai_model',{op:'chat',id,params})
    signal.throwIfAborted()
    return unwrap(result as Record<string,unknown>,settings?.api?.format)
  }catch(error){
    signal.throwIfAborted()
    if(error==='CANCELLED')throw new DOMException('已取消','AbortError')
    throw Error(errors[String(error)]??'模型请求失败')
  }finally{
    signal.removeEventListener('abort',cancel)
    window.removeEventListener('pagehide',cancel)
  }
}
