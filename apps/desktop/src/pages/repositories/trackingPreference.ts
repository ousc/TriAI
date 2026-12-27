// A local display preference. Neither a stored value nor a URL is a repository
// capability. Only identities from the current authenticated status may match.
const prefix='triAI.tracking.v1.'
const saltKey=prefix+'salt'
const pending=new Map<string,Promise<void>>()
const hex=(bytes:ArrayBufferLike)=>Array.from(new Uint8Array(bytes),n=>n.toString(16).padStart(2,'0')).join('')
async function digest(...parts:string[]){
  const input=new TextEncoder().encode(JSON.stringify(parts))
  return hex(await crypto.subtle.digest('SHA-256',input))
}
async function storageKey(scope:string,create:boolean){
  if(!globalThis.crypto?.subtle)return
  let salt=localStorage.getItem(saltKey)
  if(!salt||!/^[0-9a-f]{64}$/.test(salt)){
    if(!create)return
    salt=hex(crypto.getRandomValues(new Uint8Array(32)).buffer)
    localStorage.setItem(saltKey,salt)
  }
  return prefix+await digest('scope',salt,scope)
}

export function rememberTracking(workspace:string,repository:string,value:string|undefined,grant:AbortSignal){
  if(grant.aborted)return
  const scope=JSON.stringify([workspace,repository])
  // Finish writes in click order, including a quick switch away and back.
  const write=Promise.resolve(pending.get(scope)).then(async()=>{
    if(grant.aborted)return
    const key=await storageKey(scope,value!==undefined)
    if(!key||grant.aborted)return
    if(value===undefined)localStorage.removeItem(key)
    else{
      const tag=await digest('binding',key,value)
      if(!grant.aborted)localStorage.setItem(key,tag)
    }
  }).catch(()=>{ /* Unavailable local storage leaves the in-memory choice intact. */ })
  pending.set(scope,write)
  void write.then(()=>{if(pending.get(scope)===write)pending.delete(scope)})
}

export async function restoreTracking(workspace:string,repository:string,choices:readonly string[],
  current:()=>boolean):Promise<string|undefined>{
  const scope=JSON.stringify([workspace,repository])
  try{
    await pending.get(scope)
    if(!current())return
    const key=await storageKey(scope,false)
    if(!key||!current())return
    const stored=localStorage.getItem(key)
    if(!stored||!/^[0-9a-f]{64}$/.test(stored))return
    for(let start=0;start<choices.length;start+=16){
      if(!current())return
      const batch=choices.slice(start,start+16)
      const tags=await Promise.all(batch.map(value=>digest('binding',key,value)))
      const index=tags.indexOf(stored)
      if(index!==-1){
        if(current()&&!pending.has(scope)&&localStorage.getItem(key)===stored)return batch[index]
        return
      }
    }
    // A removed or rebound target must not become selected if its ID is reused.
    if(current()&&!pending.has(scope)&&localStorage.getItem(key)===stored)localStorage.removeItem(key)
  }catch{ /* A preference is optional. Keep the live status selection. */ }
}
