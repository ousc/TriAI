import type {SavedSetup,SetupPicker,SetupRepository} from '../../api/setup'
import {manifest,parseManifest,type ManifestItem} from '../repositories/RepositoryManifest'

export type SetupPort={
  snapshot:()=>{busy:boolean;blocked:boolean;draft:boolean;saved?:SavedSetup;rows:SetupRepository[];portable:ManifestItem[]}
  scan:()=>Promise<unknown>
  importRows:(rows:ManifestItem[])=>void
  retry:()=>Promise<unknown>
  stage:(rows:SetupRepository[],sources:ManifestItem[])=>void
  saved:(record:SavedSetup,sources:ManifestItem[])=>void
  finish:(result?:{files:number;spans:number},error?:unknown)=>void
  reveal:()=>void
}
const ports=new WeakMap<SetupPicker,SetupPort>()
export const setupPort=(picker:SetupPicker)=>ports.get(picker)
export function registerSetup(picker:SetupPicker,port:SetupPort){
  ports.set(picker,port)
  return ()=>{if(ports.get(picker)===port)ports.delete(picker)}
}

// File contents stay in the editor. Neither an absolute path nor the text of
// an imported document is returned to the model or accepted as a tool input.
export async function selectManifest(signal:AbortSignal){
  const file=await new Promise<File|undefined>((resolve,reject)=>{
    const input=document.createElement('input')
    input.type='file'
    input.accept='.json,application/json'
    input.hidden=true
    const finish=(value?:File)=>{
      signal.removeEventListener('abort',cancel)
      input.remove()
      resolve(value)
    }
    const cancel=()=>finish()
    signal.addEventListener('abort',cancel,{once:true})
    input.oncancel=cancel
    input.onchange=()=>finish(input.files?.[0])
    document.body.append(input)
    try{
      if(typeof input.showPicker==='function')input.showPicker()
      else input.click()
    }catch{reject(new Error('FORBIDDEN'));finish()}
  })
  signal.throwIfAborted()
  if(!file)return
  if(file.size>16*1024*1024)throw new Error('LIMIT')
  const text=await file.text()
  signal.throwIfAborted()
  try{return parseManifest(text)}catch{throw new Error('BAD_MANIFEST')}
}

export async function exportRows(rows:ManifestItem[]){
  if(!rows.length||rows.some(row=>!row.branches.length))return {error:'NO_SELECTION'}
  const bridge=(window as Window & {__TAURI_INTERNALS__?:{invoke:(op:string,args:object)=>Promise<boolean>}}).__TAURI_INTERNALS__
  if(!bridge)return {error:'UNAVAILABLE'}
  const saved=await bridge.invoke('triai_manifest',{json:manifest(rows)})
  return saved===true?{exported:rows.length}:{error:'CANCELLED'}
}
