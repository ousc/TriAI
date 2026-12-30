// Device-local, independent of any authenticated workspace. Nothing in this
// database is a repository grant or a source of live query grants.
import {decodeKnowledge,type Knowledge} from './knowledge'

export type Archive={id:string;name:string;release:string;count:number;time:number;pins?:{repo:string;commit:string;files:number}[]}
const catalog='catalog',data='archives'
async function transaction<T>(mode:IDBTransactionMode,run:(tx:IDBTransaction)=>IDBRequest<T>){
  const db=await new Promise<IDBDatabase>((resolve,reject)=>{
    const open=indexedDB.open('triai-readonly-atlas/1',1)
    open.onupgradeneeded=()=>{
      open.result.createObjectStore(catalog,{keyPath:'id'})
      open.result.createObjectStore(data)
    }
    open.onsuccess=()=>resolve(open.result)
    open.onerror=()=>reject(open.error)
  })
  try{
    return await new Promise<T>((resolve,reject)=>{
      const tx=db.transaction([catalog,data],mode)
      tx.onabort=()=>reject(tx.error)
      try{
        const result=run(tx)
        tx.oncomplete=()=>resolve(result.result)
      }catch(e){tx.abort();reject(e)}
    })
  }finally{db.close()}
}

async function identity(blob:Blob){
  const hash=await crypto.subtle.digest('SHA-256',await blob.arrayBuffer())
  return Array.from(new Uint8Array(hash),b=>b.toString(16).padStart(2,'0')).join('')
}

export async function listArchives():Promise<Archive[]>{
  const rows:Archive[]=await transaction('readonly',tx=>tx.objectStore(catalog).getAll())
  return rows.sort((a,b)=>b.time-a.time)
}

export async function importArchive(file:File,active:()=>boolean){
  // Detach from the file picker. Only persist the validated compressed bytes.
  const blob=new Blob([await file.arrayBuffer()],{type:'application/gzip'})
  const knowledge=await decodeKnowledge(blob)
  if(!active())return
  try{
    const id=await identity(blob)
    if(!active())return
    const entry:Archive={id,name:file.name,release:knowledge.release,count:knowledge.repositories.length,time:Date.now(),
      pins:knowledge.repositories.map(({repo,commit,files})=>({repo,commit,files:files.length}))}
    await transaction('readwrite',tx=>{
      tx.objectStore(data).put(blob,id)
      return tx.objectStore(catalog).put(entry)
    })
    recent={id,data:new WeakRef(knowledge)}
    return {knowledge,entry}
  }catch{return {knowledge}}
}

export async function openArchive(entry:Archive){
  const blob:Blob=await transaction('readonly',tx=>tx.objectStore(data).get(entry.id))
  if(!blob||await identity(blob)!==entry.id)throw Error('知识包副本缺失或已改变，请重新导入。')
  const result=await decodeKnowledge(blob)
  if(result.release!==entry.release||result.repositories.length!==entry.count)throw Error('知识包目录已改变，请重新导入。')
  return result
}

export async function removeArchive(id:string){
  await transaction('readwrite',tx=>{
    tx.objectStore(data).delete(id)
    return tx.objectStore(catalog).delete(id)
  })
}

// Reuse only the presentation layer of a matching local publication. A
// package never extends a live grant, supplies links or adds files to it.
let recent:{id:string;data:WeakRef<Knowledge>}|undefined
export function projectArchitecture(data:Knowledge,repo:string,commit:string,files:string[]){
  const pin=data.repositories.find(r=>r.repo===repo&&r.commit===commit)
  if(!pin||pin.files.length!==files.length)return
  const grant=new Set(files)
  if(grant.size!==files.length||!pin.files.every(p=>grant.has(p)))return
  const architecture=data.architecture?.filter(row=>row.repo===repo)
  const hierarchy=data.hierarchy?.filter(row=>row.repo===repo&&row.commit===commit)
  if(!architecture?.length&&!hierarchy?.length)return
  const texts:Record<string,string>=Object.create(null)
  for(const path of files){
    const key=[repo,commit,path].join('/')
    if(typeof data.texts[key]==='string')texts[key]=data.texts[key]
  }
  return {architecture,hierarchy:hierarchy?.length?hierarchy:undefined,texts}
}
export async function matchingArchitecture(repo:string,commit:string,files:string[],signal?:AbortSignal){
  if(typeof indexedDB==='undefined')return
  for(const entry of await listArchives().catch(()=>[])){
    signal?.throwIfAborted()
    if(entry.pins&&!entry.pins.some(p=>p.repo===repo&&p.commit===commit&&p.files===files.length))continue
    let data=recent?.id===entry.id?recent.data.deref():undefined
    if(!data){
      data=await openArchive(entry).catch(()=>undefined)
      if(!data)continue
      recent={id:entry.id,data:new WeakRef(data)}
    }
    signal?.throwIfAborted()
    const result=projectArchitecture(data,repo,commit,files)
    if(result)return result
  }
}
