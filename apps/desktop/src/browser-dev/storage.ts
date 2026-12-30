import {manifest,parseManifest,type ManifestItem} from '../pages/repositories/RepositoryManifest'

export {repositoryViewKey} from '../navigation/useSessionTab'
const key='triai.browser.repositories.v1'+(document.documentElement.dataset.account??'')
export function readCatalog():ManifestItem[]{
  const saved=localStorage.getItem(key)
  return saved===null?[]:parseManifest(saved)
}
export function writeCatalog(rows:ManifestItem[]){
  if(!rows.length){
    localStorage.removeItem(key)
    return []
  }
  const data=manifest(rows)
  const normalized=parseManifest(data)
  const saved:ManifestItem[]=JSON.parse(data).repositories
  if(rows.some((row,i)=>row.url!==saved[i].url))throw Error()
  localStorage.setItem(key,data)
  return normalized
}
