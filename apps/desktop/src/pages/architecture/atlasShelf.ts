// Device-local, independent of any authenticated workspace. Nothing in this
// database is a repository grant or a source for live workspace queries.
import {decodeKnowledge} from './knowledge'

export type Archive={id:string;name:string;release:string;count:number;time:number}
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
    const entry:Archive={id,name:file.name,release:knowledge.release,count:knowledge.repositories.length,time:Date.now()}
    await transaction('readwrite',tx=>{
      tx.objectStore(data).put(blob,id)
      return tx.objectStore(catalog).put(entry)
    })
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
