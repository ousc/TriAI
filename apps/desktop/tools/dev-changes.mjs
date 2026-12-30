import {execFile} from 'node:child_process'
import {promisify} from 'node:util'

const run=promisify(execFile)
const env={
  PATH:'/usr/bin:/bin',LC_ALL:'C',GIT_CONFIG_NOSYSTEM:'1',GIT_CONFIG_GLOBAL:'/dev/null',
  GIT_ALLOW_PROTOCOL:'',GIT_LITERAL_PATHSPECS:'1',GIT_NO_REPLACE_OBJECTS:'1',
  GIT_NO_LAZY_FETCH:'1',GIT_TERMINAL_PROMPT:'0',GIT_OPTIONAL_LOCKS:'0',
}
const oid=/^(?:[a-f0-9]{40}|[a-f0-9]{64})$/
const fail=code=>{throw Error(code)}
async function read(repo,args,maxBuffer,partial=false){
  try{
    return (await run('/usr/bin/git',['-c','core.hooksPath=/dev/null','-c','protocol.allow=never',...args],
      {cwd:repo,env,encoding:'buffer',timeout:30000,maxBuffer})).stdout
  }catch(error){
    if(error.code==='ERR_CHILD_PROCESS_STDIO_MAXBUFFER'){
      if(partial&&Buffer.isBuffer(error.stdout)&&error.stdout.length>=maxBuffer)return error.stdout
      fail('TOO_LARGE')
    }
    fail('UNAVAILABLE')
  }
}

// The caller supplies a graph computed from previously authorized branch pins.
// Both ends of an arbitrary comparison must appear in that graph, even for patches.
export async function changes({repo,graph,includeDirs=[],commit,path,offset=0,compare,from,historyOffset=0}){
  if(!oid.test(commit)||!Number.isSafeInteger(offset)||offset<0||
    !Number.isSafeInteger(historyOffset)||historyOffset<0)fail('BAD_FRAME')
  if(path!=null&&(typeof path!=='string'||!path||Buffer.byteLength(path)>8192||path.includes('\0')))fail('BAD_FRAME')
  const nodes=graph.nodes
  const reachable=id=>typeof id==='string'&&oid.test(id)&&nodes.some(row=>row.commit===id)
  if(!reachable(commit)||compare!=null&&!reachable(compare)||from!=null&&!reachable(from))fail('FORBIDDEN')
  commit=compare??commit
  const history=nodes.slice(historyOffset,historyOffset+100)
  const page={history,historyOffset,hasOlder:historyOffset+history.length<nodes.length}
  // Read actual commit headers, including a parent outside a shallow checkout.
  // Missing parent objects must not silently turn the diff into a root comparison.
  const headers=(await read(repo,['cat-file','commit',commit],8*1024*1024)).toString().split('\n\n',1)[0]
  const parent=from??/^parent (.*)$/m.exec(headers)?.[1]??null
  if(parent!==null&&!reachable(parent))fail('UNAVAILABLE')
  const command=parent?['diff']:['diff-tree','--root','-r','--no-commit-id']
  const range=parent?[parent,commit]:[commit]
  const options=['--no-color','--no-renames','--no-ext-diff','--no-textconv','--ignore-submodules=none']
  const stats=await read(repo,[...command,...options,'--numstat','-z',...range,'--',...includeDirs.map(d=>d+'/')],8*1024*1024)
  const files=[]
  let index=0,found=false
  const decoder=new TextDecoder('utf-8',{fatal:true,ignoreBOM:true})
  for(let start=0;start<stats.length;){
    const end=stats.indexOf(0,start)
    if(end<0)fail('UNAVAILABLE')
    const row=decoder.decode(stats.subarray(start,end))
    start=end+1
    const match=/^(\d+|-)\t(\d+|-)\t([\s\S]+)$/.exec(row)
    if(!match)fail('UNAVAILABLE')
    const [,added,deleted,file]=match
    if(path!=null){
      if(file===path){found=true;break}
    }else if(index++>=offset){
      if(files.length===1000)return {commit,parent,...page,files,truncated:true}
      files.push({path:file,added:added==='-'?null:Number(added),deleted:deleted==='-'?null:Number(deleted)})
    }
  }
  if(path==null)return {commit,parent,...page,files,truncated:false}
  if(!found)fail('FORBIDDEN')
  const limit=512*1024
  const bytes=await read(repo,[...command,...options,'--patch',...range,'--',path],limit+1,true)
  return {commit,parent,path,patch:bytes.subarray(0,limit).toString(),truncated:bytes.length>limit}
}
