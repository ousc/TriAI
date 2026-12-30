import type {AtlasLink} from './atlasData'
import type {Snapshot} from '../pages/architecture/model'
import {validDirectories} from './directoryScope'

type Pin = {name:string;commit:string;branch:string;files?:readonly string[];includeDirs?:readonly string[]}
type Location = {name:string;commit:string;path:string}

// The local architecture reader supplies an explicitly opened AR release. Do
// not persist it, grant repositories through it, or join different releases.
let active: AtlasLink[] = []
export function setBuildSnapshot(snapshot:Snapshot|undefined){
  const result:AtlasLink[]=[]
  const seen=new Set<number>()
  for(const edge of snapshot?.edges??[]){
    if(edge.kind!=='gn-external'||edge.status!=='verified'||edge.source===edge.target)continue
    for(const index of edge.supports){
      if(seen.has(index))continue
      seen.add(index)
      const row=snapshot!.facts[index]
      if(row.stage!=='AR04'||row.kind!=='contract'||row.status!=='verified'||row.gap||
         row.repo!==edge.source||row.target_repo!==edge.target||row.attrs.resource_kind!==edge.kind)continue
      const a=row.evidence.find(x=>x.file.repo===edge.source)
      const b=[...row.evidence].reverse().find(x=>x.file.repo===edge.target)
      if(!a||!b||a.line<1||b.line<1||!a.text.trim()||!b.text.trim()||
         !validDirectories([a.file.path])||!validDirectories([b.file.path]))continue
      result.push({
        kind:'gn-external',status:'verified',count:1,
        source:edge.source,sourceCommit:a.file.commit,from:a.file.path,line:a.line,text:a.text,
        target:edge.target,targetCommit:b.file.commit,to:b.file.path,endLine:b.line,targetText:b.text,
        resource:[row.attrs.binding==='component-manifest'?'组件清单依赖':'构建依赖声明',row.attrs.resource,row.condition].filter(Boolean).join(' · '),
      })
    }
  }
  active=result
  window.dispatchEvent(new Event('triai:build-links'))
  return result.length
}

export async function loadBuildLinks(pins:readonly Pin[],signal?:AbortSignal,file?:Location):Promise<AtlasLink[]>{
  signal?.throwIfAborted()
  if(!active.length)return []
  const authorized=new Map<string,(path:string)=>boolean>()
  for(const pin of pins){
    const key=pin.name+'\0'+pin.commit
    const scope=pin.includeDirs
    if(!pin.files&&!scope||scope&&!validDirectories(scope))continue
    const files=pin.files&&new Set(pin.files)
    const previous=authorized.get(key)
    authorized.set(key,path=>
      ((!files||files.has(path))&&(!scope?.length||scope.some(dir=>path.startsWith(dir+'/'))))||
      !!previous?.(path))
  }
  return active.filter(e=>
    (!file||file.name===e.source&&file.commit===e.sourceCommit&&file.path===e.from||
      file.name===e.target&&file.commit===e.targetCommit&&file.path===e.to)&&
    authorized.get(e.source+'\0'+e.sourceCommit)?.(e.from)&&
    authorized.get(e.target+'\0'+e.targetCommit)?.(e.to))
}
