import type {FileEntry} from './library'
import type {bodies} from './usageBody'
import {grammarFor} from './grammarMap'

/** A supported language with no resolvable bodies returns [], never a lexical fallback. */
export async function treeBodies(file:FileEntry):Promise<ReturnType<typeof bodies>|undefined>{
  if(!grammarFor(file.name))return
  if(file.md.length>2_000_000)return []
  if(import.meta.env.SSR){
    const {parseSymbols}=await import('./parseSymbols')
    return (await parseSymbols(file.name,file.md,true))?.rows??[]
  }
  const {workerBodies}=await import('./navigationIndex')
  const rows=await workerBodies(file.name,file.md)
  if(!rows)throw Error('UNAVAILABLE')
  return rows
}
