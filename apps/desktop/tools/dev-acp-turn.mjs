import {agentEnv,disposeAgentDirectory} from './dev-agent-env.mjs'
// Local Vite only. One child per turn, keyed by the bridge's HttpOnly session.
import {spawn} from 'node:child_process'
import {mkdtemp,rm,stat} from 'node:fs/promises'
import {homedir,tmpdir} from 'node:os'
import {join} from 'node:path'

const FRAME=4*1024*1024
const sessions=new WeakMap()
const string=x=>typeof x==='string'
const object=x=>x!==null&&typeof x==='object'&&!Array.isArray(x)
const valid=ok=>{if(!ok)throw Error('BAD_FRAME')}
function label(x){
  valid(string(x)&&x.trim()&&!/[\p{Cc}\u202a-\u202e\u2066-\u2069]/u.test(x))
  return x
}
function options(rows){
  valid(Array.isArray(rows))
  return rows.filter(r=>['model','thought_level','mode','speed'].includes(r.category))
    .flatMap(r=>{
      const item={id:label(r.id),name:label(r.name),category:r.category,type:r.type}
      if(r.type==='boolean'&&typeof r.currentValue==='boolean')return [{...item,currentValue:r.currentValue}]
      if(r.type!=='select')return []
      return [{...item,currentValue:label(r.currentValue),options:r.options.flatMap(o=>o.options??[o])
        .map(o=>({value:label(o.value),name:label(o.name)}))}]
    })
}

// Never forward raw adapter errors, tool output, credentials or account details.
function project(peer,msg){
  valid(msg?.jsonrpc==='2.0')
  const {id,method,params:p,result:r,error}=msg
  const frame={jsonrpc:'2.0',id}
  if(method){
    valid(id===undefined||string(id)||Number.isSafeInteger(id))
    if(p?.sessionId===peer.sid&&peer.sid){
      const sessionId=peer.sid
      if(method==='session/request_permission'&&id!==undefined){
        valid(Array.isArray(p.options)&&p.options.length<=128&&!peer.permissions.has(id))
        const choices=p.options.map(({kind,optionId})=>({kind:label(kind),optionId:label(optionId)}))
        peer.permissions.set(id,choices)
        const {title,kind}=p.toolCall??{}
        return {...frame,method,params:{sessionId,options:choices,toolCall:{
          title:string(title)?title:'',kind:['read','search','think'].includes(kind)?kind:null}}}
      }
      if(method==='session/update'){
        const {sessionUpdate,content,title,status}=p.update??{}
        let update
        if(sessionUpdate==='agent_message_chunk'&&content?.type==='text'&&string(content.text))
          update={sessionUpdate,content:{type:'text',text:content.text}}
        if(sessionUpdate==='config_option_update')update={sessionUpdate,configOptions:options(p.update.configOptions)}
        if(sessionUpdate==='current_mode_update')update={sessionUpdate,currentModeId:label(p.update.currentModeId)}
        if(sessionUpdate==='tool_call'||sessionUpdate==='tool_call_update'&&status==='failed')
          update={sessionUpdate,title:string(title)?title:'',status:status==='failed'?'failed':undefined}
        if(update)return {...frame,method,params:{sessionId,update}}
      }
    }
    return {...frame,method:'unsupported'}
  }
  valid(Number.isSafeInteger(id)&&peer.pending?.id===id)
  const pending=peer.pending.method
  peer.pending=null
  if(error){
    const raw=error.data??{},data={}
    if(raw.reason==='claude_subscription_not_supported')data.reason=raw.reason
    if(['org_pin_mismatch','org_config_refused','cwd_unavailable','proxy_invalid'].includes(raw.startupFailureReason))
      data.startupFailureReason=raw.startupFailureReason
    if(Array.isArray(raw.settingsErrors))data.settingsErrors=[]
    for(const k of ['codexErrorInfo','errorKind'])if(['rate_limit','rateLimitExceeded','contextWindowExceeded',
      'context_length_exceeded','modelNotFound','serverOverloaded','overloaded','transport_lost','worker_shutdown'].includes(raw[k]))data[k]=raw[k]
    return {...frame,error:{code:Number.isSafeInteger(error.code)?error.code:-32603,data}}
  }
  valid(object(r))
  const result={}
  if(pending==='initialize'){
    valid(r.protocolVersion===1)
    peer.ready=true
    const caps=r.agentCapabilities
    result.protocolVersion=1
    result.agentCapabilities={promptCapabilities:{image:caps?.promptCapabilities?.image===true}}
    if(object(caps?.auth?.status))result.agentCapabilities.auth={status:{}}
  }
  if(pending==='auth/status'&&['authenticated','unauthenticated','unknown'].includes(r.state))result.state=r.state
  if(pending==='session/new')result.sessionId=peer.sid=label(r.sessionId)
  if(['end_turn','max_tokens','max_turn_requests','refusal','cancelled'].includes(r.stopReason))result.stopReason=r.stopReason
  if(r.configOptions)result.configOptions=peer.options=options(r.configOptions)
  if(Array.isArray(r.models?.availableModels)){
    result.models={currentModelId:label(r.models.currentModelId),availableModels:r.models.availableModels
      .map(m=>({modelId:label(m.modelId),name:label(m.name)}))}
    peer.models=result.models.availableModels
  }
  return {...frame,result}
}

// Reconstruct each request. Neither arbitrary RPCs nor caller-supplied process
// options, extensions, paths, commands or MCP servers cross this boundary.
function request(peer,msg){
  valid(msg?.jsonrpc==='2.0')
  const {id,method,params:p}=msg
  const base={jsonrpc:'2.0',id}
  if(!method){
    valid(string(id)||Number.isSafeInteger(id))
    if(msg.error?.code===-32601)return {...base,error:{code:-32601,message:'Method not found'}}
    const choices=peer.permissions.get(id),choice=msg.result?.outcome
    valid(choices&&choice)
    const outcome={outcome:choice.outcome}
    if(process.env.TRIAI_STATE)outcome.outcome='cancelled'
    else if(choice.outcome==='selected'){
      const found=choices.filter(o=>o.optionId===choice.optionId)
      valid(found.length===1&&found[0].kind==='allow_once')
      outcome.optionId=choice.optionId
    }else valid(choice.outcome==='cancelled')
    peer.permissions.delete(id)
    return {...base,result:{outcome}}
  }
  valid(object(p))
  const sessionId=peer.sid
  if(method==='session/cancel'){
    valid(sessionId&&p.sessionId===sessionId&&id===undefined)
    return {...base,method,params:{sessionId}}
  }
  valid(!peer.pending&&Number.isSafeInteger(id)&&id>0)
  let params
  if(method==='initialize'){
    valid(!peer.ready&&p.protocolVersion===1)
    params={protocolVersion:1,clientCapabilities:{},clientInfo:{name:'triai',version:'0.1.0'}}
  }else if(method==='auth/status'){
    valid(peer.ready&&!sessionId)
    params={}
  }else if(method==='session/new'){
    valid(peer.ready&&!sessionId&&p.cwd===peer.cwd&&Array.isArray(p.mcpServers)&&!p.mcpServers.length)
    params={cwd:peer.cwd,mcpServers:[]}
  }else{
    valid(sessionId&&p.sessionId===sessionId)
    if(method==='session/set_config_option'){
      valid(peer.options?.some(o=>o.id===p.configId&&o.options?.some(v=>v.value===p.value)))
      params={sessionId,configId:p.configId,value:p.value}
    }else if(method==='session/set_model'){
      valid(peer.models?.some(m=>m.modelId===p.modelId))
      params={sessionId,modelId:p.modelId}
    }else if(method==='session/prompt'){
      valid(Array.isArray(p.prompt)&&p.prompt.length)
      params={sessionId,prompt:p.prompt.map(block=>{
        if(block?.type==='text'&&string(block.text))return {type:'text',text:block.text}
        valid(block?.type==='image'&&['image/png','image/jpeg','image/webp','image/gif'].includes(block.mimeType)&&string(block.data))
        return {type:'image',mimeType:block.mimeType,data:block.data}
      })}
    }else throw Error('BAD_FRAME')
  }
  peer.pending={id,method}
  return {...base,method,params}
}

function stop(peer){
  if(peer.closed)return
  peer.closed=true
  const child=peer.child
  if(child?.pid){
    child.stdin.destroy()
    try{process.kill(-child.pid,'SIGTERM')}catch{child.kill()}
    const timer=setTimeout(()=>{try{process.kill(-child.pid,'SIGKILL')}catch{}},1000)
    timer.unref()
  }
  if(peer.cwd)void disposeAgentDirectory(peer.cwd,child)
}

async function start(peer,provider){
  const bin=provider==='codex'?'codex-acp':provider==='claude'?'claude-agent-acp':null
  valid(bin)
  const executable=join(process.env.TRIAI_ACP_BIN??join(homedir(),'.local/share/triai/acp/node_modules/.bin'),bin)
  if(!(await stat(executable).catch(()=>null))?.isFile())throw Error('MISSING_TOOL')
  const cwd=await mkdtemp(join(tmpdir(),'triai-turn-'))
  if(peer.closed){await rm(cwd,{recursive:true,force:true});throw Error('CLOSED')}
  peer.cwd=cwd
  const env=await agentEnv(provider,cwd).catch(async error=>{await rm(cwd,{recursive:true,force:true});throw error})
  const child=peer.child=spawn(process.execPath,[executable],{cwd,env,stdio:['pipe','pipe','ignore'],detached:true})
  const close=()=>stop(peer)
  child.on('error',close);child.stdin.on('error',close);child.stdout.on('error',close);child.once('close',close)
  let tail=Buffer.alloc(0)
  child.stdout.on('data',chunk=>{
    if(peer.closed)return
    try{
      let buf=tail.length?Buffer.concat([tail,chunk]):chunk
      let i
      while((i=buf.indexOf(10))>=0){
        valid(i<FRAME&&peer.queue.length<4096&&peer.bytes+i<=FRAME*4)
        const message=project(peer,JSON.parse(buf.toString('utf8',0,i)))
        peer.queue.push({message,size:i})
        peer.bytes+=i
        buf=buf.subarray(i+1)
      }
      valid(buf.length<FRAME)
      tail=buf
    }catch{peer.error='BAD_FRAME';close()}
  })
  return {cwd}
}

export function disposeTurns(session){
  const turns=sessions.get(session)
  if(turns)for(const peer of turns.values())peer.dispose()
  sessions.delete(session)
}

export async function acpTurn(session,{op,id,params}){
  valid(string(id)&&/^[a-zA-Z0-9_.:-]{1,128}$/.test(id))
  let turns=sessions.get(session)
  if(!turns){turns=new Map();sessions.set(session,turns)}
  const peer=turns.get(id)
  if(op==='open'){
    if(peer||turns.size>=4)throw Error('BUSY')
    const turn={queue:[],bytes:0,permissions:new Map()}
    turn.dispose=()=>{clearTimeout(turn.timer);stop(turn);turns.delete(id)}
    turns.set(id,turn)
    turn.timer=setTimeout(turn.dispose,120000)
    turn.timer.unref()
    try{return await start(turn,params?.provider)}
    catch(e){if(turns.get(id)===turn)turn.dispose();throw e}
  }
  if(op==='close'){peer?.dispose();return null}
  if(!peer&&op==='poll')return {messages:[],closed:true}
  if(!peer?.child)throw Error('CLOSED')
  peer.timer.refresh()
  if(peer.error){peer.dispose();throw Error('BAD_FRAME')}
  if(op==='poll'){
    const messages=[]
    let size=0
    while(peer.queue.length&&messages.length<256&&size<FRAME){
      const item=peer.queue.shift()
      messages.push(item.message);size+=item.size;peer.bytes-=item.size
    }
    const closed=!!peer.closed&&!peer.queue.length
    if(closed)peer.dispose()
    return {messages,closed}
  }
  valid(op==='send'&&object(params)&&Buffer.byteLength(JSON.stringify(params))<FRAME)
  if(peer.closed)throw Error('CLOSED')
  if(peer.child.stdin.writableNeedDrain)throw Error('BUSY')
  const line=JSON.stringify(request(peer,params))+'\n'
  const timer=setTimeout(()=>stop(peer),30000)
  peer.child.stdin.write(line,()=>clearTimeout(timer))
  return null
}
