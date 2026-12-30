import {entry,type FileEntry} from '../pages/documents/library'
import {links,verify,extract,type Span} from '../pages/documents/linkStore'
import type {AtlasLink} from './atlasData'

type Pin={name:string;commit:string;branch:string;url?:string|null;workspace?:string;repository?:string}
type Read=(file:{repo:string;commit:string;branch:string;url?:string|null;path:string;signal?:AbortSignal})=>Promise<string>

// Local selections are separate from published facts. Revalidate both
// anchors against immutable content before exposing even a candidate.
export async function localAtlas(pins:readonly Pin[],authorized:(repo:string,commit:string,path:string)=>boolean,
  read:Read,signal?:AbortSignal){
  const edges:AtlasLink[][]=[]
  const tasks=pins.entries()
  let skipped=0
  async function run(){
    for(const [i,pin] of tasks){
      const {name,commit,branch,url,workspace,repository}=pin
      signal?.throwIfAborted()
      const scope=JSON.stringify(workspace?[workspace,repository,commit]:url?['url',url,commit]:[name,commit])
      const rows=await links(scope,undefined,signal).catch(()=>{skipped++;return []})
      const cache=new Map<string,FileEntry>()
      const load=async(path:string)=>{
        signal?.throwIfAborted()
        const cached=cache.get(path)
        if(cached)return cached
        if(!authorized(name,commit,path))throw Error('FORBIDDEN')
        const file=await entry(path,await read({repo:name,commit,branch,url,path,signal}))
        if(cache.size>=4)cache.delete(cache.keys().next().value!)
        cache.set(path,file)
        return file
      }
      async function checked(span:Span){
        await verify(load,span)
        return extract(await load(span.path),span.start,span.end)
      }
      const items:AtlasLink[]=[]
      for(const {origin,kind,from,to} of rows){
        try{
          const text=await checked(from),targetText=await checked(to)
          items.push({source:name,sourceCommit:commit,from:from.path,line:from.start,sourceLastLine:from.end,text,
            target:name,targetCommit:commit,to:to.path,endLine:to.start,targetLastLine:to.end,targetText,
            kind:'reference',resource:(origin==='agent'?'Agent ':'手动')+kind,status:'candidate',count:1})
        }catch{signal?.throwIfAborted();skipped++}
      }
      edges[i]=items
    }
  }
  await Promise.all([run(),run()])
  signal?.throwIfAborted()
  return {edges:edges.flat(),skipped}
}
