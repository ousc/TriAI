import {rm,readFile,mkdir,writeFile} from 'node:fs/promises'
import {join} from 'node:path'

// Browser turns use a fresh Codex home. Never inherit a developer's sessions,
// account cookies, plugins, terminal configuration or MCP registrations.
export async function agentEnv(provider,cwd){
 const env=Object.fromEntries(['HOME','PATH','LANG','TMPDIR','CODEX_HOME','CLAUDE_CONFIG_DIR']
   .filter(k=>process.env[k]).map(k=>[k,process.env[k]]))
 if(!process.env.TRIAI_STATE)return env
 env.HOME=cwd
 delete env.CLAUDE_CONFIG_DIR
 delete env.CODEX_HOME
 if(provider!=='codex'||!process.env.TRIAI_CODEX_CONFIG)return env
 const file=join(process.env.CREDENTIALS_DIRECTORY,'codex.json')
 const auth=JSON.parse(await readFile(file,'utf8'))
 if(auth.auth_mode!=='apikey'||typeof auth.OPENAI_API_KEY!=='string'||!auth.OPENAI_API_KEY.trim())throw Error('AUTH_REQUIRED')
 env.CODEX_HOME=join(cwd,'.codex')
 await mkdir(env.CODEX_HOME,{mode:0o700})
 await writeFile(join(env.CODEX_HOME,'config.toml'),await readFile(process.env.TRIAI_CODEX_CONFIG),{mode:0o600})
 await writeFile(join(env.CODEX_HOME,'auth.json'),JSON.stringify({auth_mode:'apikey',OPENAI_API_KEY:auth.OPENAI_API_KEY.trim()}),{mode:0o600})
 return env
}

export async function disposeAgentDirectory(cwd,child){
 if(child?.pid&&child.exitCode===null&&child.signalCode===null){
  await new Promise(resolve=>{
   const timeout=setTimeout(resolve,1200)
   child.once('close',()=>{clearTimeout(timeout);resolve()})
  })
 }
 try{await rm(cwd,{recursive:true,force:true,maxRetries:6,retryDelay:100})}
 catch{console.warn('ACP temporary directory cleanup pending')}
}
