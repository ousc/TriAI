import {agentEnv,disposeAgentDirectory} from './dev-agent-env.mjs'
import {spawn} from 'node:child_process'
import {mkdtemp,rm,stat} from 'node:fs/promises'
import {homedir,tmpdir} from 'node:os'
import {join} from 'node:path'
import {createInterface} from 'node:readline'

// Only inspect model configuration. Never accept commands, prompts or paths from the page.
export async function inspectAgent(id) {
  const bin=id==='codex'?'codex-acp':id==='claude'?'claude-agent-acp':null
  if(!bin)throw Error('BAD_FRAME')
  const executable=join(process.env.TRIAI_ACP_BIN??join(homedir(),'.local/share/triai/acp/node_modules/.bin'),bin)
  const tool=await stat(executable).catch(e=>{
    throw Error(e.code==='ENOENT'?'MISSING_TOOL':'UNAVAILABLE')
  })
  if(!tool.isFile())throw Error('MISSING_TOOL')
  const cwd=await mkdtemp(join(tmpdir(),'triai-catalog-'))
  const env=await agentEnv(id,cwd).catch(async error=>{await rm(cwd,{recursive:true,force:true});throw error})
  const child=spawn(process.execPath,[executable],{cwd,env,stdio:['pipe','pipe','ignore'],detached:true})
  const reader=createInterface({input:child.stdout})
  let seq=0,pending,closed=false
  function stop(){closed=true;pending?.reject(Error('UNAVAILABLE'))}
  child.on('error',stop);child.stdin.on('error',stop);child.once('exit',stop)
  reader.on('line',line=>{
    try{
      const msg=JSON.parse(line)
      if(msg.method||!pending||msg.id!==seq)return
      if(msg.error){
        const data=msg.error.data
        const blocked=data?.reason==='claude_subscription_not_supported'||
          ['org_pin_mismatch','org_config_refused'].includes(data?.startupFailureReason)
        pending.reject(Error(msg.error.code===-32000&&!blocked?'AUTH_REQUIRED':'UNAVAILABLE'))
      }
      else pending.resolve(msg.result)
      pending=null
    }catch{stop()}
  })
  const timeout=setTimeout(stop,35000)
  function rpc(method,params){
    if(closed)throw Error('UNAVAILABLE')
    return new Promise((resolve,reject)=>{
      pending={resolve,reject}
      child.stdin.write(JSON.stringify({jsonrpc:'2.0',id:++seq,method,params})+'\n')
    })
  }
  function project(data){
    const configOptions=(data.configOptions??[]).filter(x=>['model','thought_level'].includes(x.category))
      .map(({id,category,currentValue,options})=>({id,category,currentValue,options:options.map(({value,name})=>({value,name}))}))
    const models=data.models&&{currentModelId:data.models.currentModelId,availableModels:data.models.availableModels?.map(({modelId,name})=>({modelId,name}))}
    return {configOptions,models}
  }
  try{
    const init=await rpc('initialize',{protocolVersion:1,clientCapabilities:{},clientInfo:{name:'triai',version:'0.1.0'}})
    if(init?.protocolVersion!==1)throw Error('UNAVAILABLE')
    // Some adapters enumerate models even when signed out. Request only the
    // advertised ACP status and never forward account details to the page.
    if(init.agentCapabilities?.auth?.status){
      const status=await rpc('auth/status',{})
      if(status?.state==='unauthenticated')throw Error('AUTH_REQUIRED')
    }
    const session=await rpc('session/new',{cwd,mcpServers:[]})
    if(!session?.sessionId)throw Error('UNAVAILABLE')
    const initial=project(session),states=[]
    const model=initial.configOptions.find(x=>x.category==='model')
    if(model&&!process.env.TRIAI_STATE){
      const select=value=>rpc('session/set_config_option',{sessionId:session.sessionId,configId:model.id,value})
      try{
        for(const {value} of model.options)if(value!==model.currentValue)states.push(project(await select(value)))
      }catch(e){
        // Model switching is optional. An explicit sign-out or disconnect is not.
        if(closed||e.message==='AUTH_REQUIRED')throw e
      }
      finally{if(!closed&&model.currentValue)await select(model.currentValue).catch(()=>{})}
    }
    return {initial,states}
  }finally{
    clearTimeout(timeout);reader.close()
    if(child.pid&&child.exitCode===null){
      try{process.kill(-child.pid,'SIGTERM')}catch{child.kill()}
    }
    await disposeAgentDirectory(cwd,child)
  }
}
