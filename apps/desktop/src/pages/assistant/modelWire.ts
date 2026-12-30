import type {TurnSettings} from './provider-state'
type Wire=Record<string,any>
const parsed=(args:string)=>JSON.parse(args)
const choice=(text:string,calls:Wire[]=[],reason='stop')=>({choices:[{message:{role:'assistant',content:text,tool_calls:calls},finish_reason:reason}]})
function tool(id:string,name:string,args:unknown){
 return {type:'function',id,function:{name,arguments:typeof args==='string'?args:JSON.stringify(args)}}
}
function parts(v:unknown,format:string){
 if(typeof v==='string')return v
 if(!Array.isArray(v))throw Error('无法读取图片')
 return v.map(block=>{
  if(block.type==='text')return format==='google'?{text:block.text}:format==='anthropic'?block:{type:'input_text',text:block.text}
  const url=block.image_url.url as string
  const m=/^data:(image\/[a-z0-9+.-]+);base64,/i.exec(url)
  if(!m)throw Error('图片格式错误')
  const data=url.slice(m[0].length)
  return format==='google'?{inlineData:{mimeType:m[1],data}}:format==='anthropic'?{type:'image',source:{type:'base64',media_type:m[1],data}}:{type:'input_image',image_url:url}
 })
}
export function wire(payload:Wire,{api,modelId:model,effort}:TurnSettings){
 if(!api||!model)throw Error('模型不可用')
 const base=api.baseUrl.replace(/\/+$/,'')
 const headers:Record<string,string>={}
 const key=api.key.trim()
 const tools:Wire[]=payload.tools?.map((t:Wire)=>t.function)??[]
 const [system,...messages]=payload.messages as Wire[]
 if(api.format==='anthropic-messages'){
  if(key)headers['x-api-key']=key
  headers['anthropic-version']='2023-06-01'
  const input=messages.map(m=>{
   if(m.role==='tool')return {role:'user',content:[{type:'tool_result',tool_use_id:m.tool_call_id,content:m.content}]}
   if(m.tool_calls?.length)return {role:'assistant',content:[...(m.content?[{type:'text',text:m.content}]:[]),
      ...m.tool_calls.map((c:Wire)=>({type:'tool_use',id:c.id,name:c.function.name,input:parsed(c.function.arguments)}))]}
   return {role:m.role,content:parts(m.content,'anthropic')}
  })
  return {endpoint:base+(base.endsWith('/v1')?'':'/v1')+'/messages',headers,payload:{model,system:system.content,messages:input,max_tokens:8192,
   ...(effort?{output_config:{effort}}:{}),...(tools.length?{tools:tools.map(t=>({name:t.name,description:t.description,input_schema:t.parameters}))}:{})}}
 }
 if(api.format==='google-generative-ai'){
  if(key)headers['x-goog-api-key']=key
  const names=new Map<string,string>()
  const contents=messages.map(m=>{
   if(m.role==='tool')return {role:'user',parts:[{functionResponse:{name:names.get(m.tool_call_id),response:{output:m.content}}}]}
   const data=parts(m.content,'google')
   return {role:m.role==='assistant'?'model':'user',parts:[...(typeof data==='string'?(data?[{text:data}]:[]):data),
    ...(m.tool_calls??[]).map((c:Wire)=>{names.set(c.id,c.function.name);return {functionCall:{name:c.function.name,args:parsed(c.function.arguments)}}})]}
  })
  return {endpoint:base+'/models/'+encodeURIComponent(model)+':generateContent',headers,payload:{contents,systemInstruction:{parts:[{text:system.content}]},
   ...(effort?{generationConfig:{thinkingConfig:{thinkingLevel:effort.toUpperCase()}}}:{}),
   ...(tools.length?{tools:[{functionDeclarations:tools.map(t=>({name:t.name,description:t.description,parametersJsonSchema:t.parameters}))}]}:{})}}
 }
 if(key)headers.authorization='Bearer '+key
 if(api.format==='openai-responses'){
  const input=messages.flatMap((m):Wire[]=>{
   if(m.role==='tool')return [{type:'function_call_output',call_id:m.tool_call_id,output:m.content}]
   return [...(m.content?[{role:m.role,content:parts(m.content,'responses')}]:[]),...(m.tool_calls??[]).map((c:Wire)=>({type:'function_call',call_id:c.id,...c.function}))]
  })
  return {endpoint:base+'/responses',headers,payload:{model,input,instructions:system.content,store:false,
   ...(effort?{reasoning:{effort}}:{}),...(tools.length?{tools:tools.map(t=>({type:'function',...t,strict:false}))}:{})}}
 }
 if(api.format!=='openai-completions')throw Error('不支持的接口协议')
 return {endpoint:base+'/chat/completions',headers,payload:{...payload,model,...(effort?{reasoning_effort:effort}:{})}}
}
export function unwrap(data:Wire,format?:string){
 if(format==='openai-responses'){
  const parts:Wire[]=data.output??[]
  return choice(parts.flatMap(p=>p.content??[]).filter(c=>c.type==='output_text').map(c=>c.text).join(''),
   parts.filter(p=>p.type==='function_call').map(p=>tool(p.call_id,p.name,p.arguments)),data.status==='incomplete'?'length':'stop')
 }
 if(format==='anthropic-messages'){
  const parts:Wire[]=data.content??[]
  return choice(parts.filter(p=>p.type==='text').map(p=>p.text).join(''),parts.filter(p=>p.type==='tool_use').map(p=>tool(p.id,p.name,p.input)),data.stop_reason==='max_tokens'?'length':'stop')
 }
 if(format==='google-generative-ai'){
  const c=data.candidates?.[0]
  const parts:Wire[]=c?.content?.parts??[]
  return choice(parts.filter(p=>!p.thought&&p.text).map(p=>p.text).join(''),parts.filter(p=>p.functionCall).map(p=>tool(p.functionCall.id??crypto.randomUUID(),p.functionCall.name,p.functionCall.args??{})),c?.finishReason==='MAX_TOKENS'?'length':'stop')
 }
 return data
}
