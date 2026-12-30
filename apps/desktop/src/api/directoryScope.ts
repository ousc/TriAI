export type DirectoryScope={includeDirs?:string[]}

// Preserve the user's order. Git names use '/' even when the client runs on Windows.
export function validDirectories(value:unknown):value is string[]{
  return Array.isArray(value)&&value.every(path=>typeof path==='string'&&path.split('/').every(
    part=>part&&part.trim()===part&&part!=='.'&&part!=='..'&&part.toLowerCase()!=='.git'&&!/[\\:\p{Cc}\p{Cs}]/u.test(part)
  ))&&new Set(value).size===value.length
}
export function directoryFields(value:unknown):DirectoryScope{
  if(value===undefined)return {}
  if(!validDirectories(value))throw Error('BAD_FRAME')
  return value.length?{includeDirs:[...value]}:{}
}
export function sameDirectories(a:DirectoryScope,b:DirectoryScope){
  return JSON.stringify(a.includeDirs??[])===JSON.stringify(b.includeDirs??[])
}
export const directoryKey=(name:string,url?:string|null)=>url?'url:'+url.trim().replace(/\/$/,'').replace(/\.git$/,''):'local:'+name
