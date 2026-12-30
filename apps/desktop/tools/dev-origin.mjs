import {execFile} from 'node:child_process'
import {lstat,realpath} from 'node:fs/promises'
import {join} from 'node:path'
import {promisify} from 'node:util'

const run=promisify(execFile)
const key='remote.origin.url'
const env={PATH:'/usr/bin:/bin',GIT_CONFIG_NOSYSTEM:'1',GIT_CONFIG_GLOBAL:'/dev/null',GIT_TERMINAL_PROMPT:'0'}

// Read the repository's own config only. In particular, don't expand includes
// or insteadOf rules that may supply a private path or embedded credentials.
async function config(dir,...args){
  const file=join(dir,'config')
  if(await realpath(file)!==file||!(await lstat(file)).isFile())throw Error('BAD_REPOSITORY')
  return (await run('/usr/bin/git',['config','--file',file,'--no-includes',...args],
    {env,timeout:5000,maxBuffer:8192})).stdout
}

export function safeOrigin(value){
  if(typeof value!=='string'||value.length>1024||/[^!-~]/.test(value))return null
  const normal=/^(https:\/\/|ssh:\/\/(?:git@)?)([a-zA-Z0-9.-]{1,253})(:[1-9]\d{0,4})?\/(.+)$/.exec(value)
  const short=/^git@([a-zA-Z0-9.-]{1,253}):(.+)$/.exec(value)
  if(!normal&&!short)return null
  const host=(normal?.[2]??short[1]).toLowerCase()
  const port=normal?.[3]??''
  const path=(normal?.[4]??short[2]).replace(/\/$/,'')
  if(Number(port.slice(1))>65535||!host.split('.').every(s=>/^[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?$/.test(s)))return null
  // Require a DNS name. Never accept numeric hosts, single-label names or local suffixes.
  if(!/\.[a-z]{2,63}$/.test(host)||/\.(?:local|localhost|internal|lan|home|arpa|invalid|localdomain)$/.test(host))return null
  if(!path.split('/').every(s=>/^[\w.][\w.-]*$/.test(s)&&!/^\.+$/.test(s)))return null
  if(/(?:^|\/)(?:gh[pousr]_|github_pat_|glpat-|gitee_pat_|gitcode_pat_)/i.test(path))return null
  return short?'git@'+host+':'+path:normal[1]+host+port+'/'+path
}

export async function readOrigin(dir){
  try{
    const raw=await config(join(await realpath(dir),'.git'),'--null','--get-all',key)
    return raw.endsWith('\0')?safeOrigin(raw.slice(0,-1)):null
  }catch{return null}
}

export async function setManagedOrigin(repo,url){
  const safe=safeOrigin(url)
  if(url!==null&&!safe)throw Error('BAD_REPOSITORY')
  if(await config(repo,'--bool','--get','core.bare')!=='true\n')throw Error('BAD_REPOSITORY')
  if(safe)await config(repo,'--replace-all',key,safe)
  else await config(repo,'--unset-all',key).catch(e=>{if(e.code!==5)throw e})
}
