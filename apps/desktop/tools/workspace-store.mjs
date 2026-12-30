import {spawn} from 'node:child_process'
import {createInterface} from 'node:readline'
const executable=process.env.TRIAI_QUERY_BIN

export async function openStore(path,digest){
 if(!/^[0-9a-f]{64}$/.test(digest))throw Error('BAD_ATLAS')
 const worker=spawn(executable,['serve',path],{stdio:['pipe','pipe','inherit']})
 const queue=[]
 createInterface({input:worker.stdout}).on('line',line=>{
  const {resolve,reject}=queue.shift()
  try{
   const {value,error}=JSON.parse(line)
   if(error)throw Error(error)
   resolve(value)
  }catch(e){reject(e)}
 })
 worker.on('close',()=>{
  for(const entry of queue)entry.reject(Error('STORE_CLOSED'))
  process.exitCode=1
  process.kill(process.pid,'SIGTERM')
 })
 function request(op,key,params){
  return new Promise((resolve,reject)=>{
   const msg=JSON.stringify({op,key,...params})
   queue.push({resolve,reject})
   worker.stdin.write(msg+'\n')
  })
 }
 const counts=new Map(),overview=new Map()
 const manifest=await request('get','manifest')
 if(manifest.digest!==digest)throw Error('STALE')
 return {
  ...manifest,
  blob:(repo,path)=>request('get','blob:'+repo+'/'+path),
  async countFiles(repo,dirs){
   const key=JSON.stringify([repo,dirs])
   if(!counts.has(key)){
    const count=await request('scope','f:'+repo+'/',{dirs})
    if(count===null)throw Error('NO_DIRECTORY')
    if(counts.size>=512)counts.clear()
    counts.set(key,count)
   }
   return counts.get(key)
  },
  files:repo=>request('range','f:'+repo+'/'),
  children:(repo,folder,dirs)=>request('children','f:'+repo+'/'+(folder?folder+'/':''),{dirs}),
  at:(repo,path)=>request('range','at:'+repo+'/'+path+'\0'),
  edges:(offset,count)=>request('range','edge:',{start:'edge:'+String(offset).padStart(12,'0'),count}),
  map(grants,focus){
   const key=JSON.stringify(grants)
   if(focus)return request('map','edge:',{grants,focus})
   if(!overview.has(key)){
    if(overview.size>=16)overview.clear()
    overview.set(key,request('map','edge:',{grants}).catch(e=>{overview.delete(key);throw e}))
   }
   return overview.get(key)
  },
  layer:repo=>request('get','layer:'+repo)
 }
}
