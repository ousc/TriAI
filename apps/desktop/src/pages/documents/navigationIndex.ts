import type {bodies} from './usageBody'
import type {Occurrence} from './grammarSymbols'
import type {FileEntry,ExtractedSymbol} from './library'
import type {UsagePin,Result} from './Usages'

type Parsed={rows:Occurrence[];partial:boolean;tree:boolean;functions?:ReturnType<typeof bodies>}
type Read=(path:string)=>Promise<{body:string;image?:string|null}>
type Pin=UsagePin&{workspace?:string;repository?:string}
const key=(pin:Pin)=>JSON.stringify([pin.workspace,pin.repository,pin.url,pin.name,pin.branch,pin.commit])
const native=()=>typeof Worker!=='undefined'&&'__TAURI_INTERNALS__' in window
const sessions=new Map<string,{paths:Set<string>;read:Read}>()
let worker:Worker|undefined
let next=0
const pending=new Map<number,(answer?:Parsed)=>void>()
function reset(){
  worker?.terminate()
  worker=undefined
  for(const finish of pending.values())finish()
  pending.clear()
}
function ask(scope:string,path:string,body?:string,terms?:string[],warm=false,functions=false):Promise<Parsed|undefined>{
  if(!worker){
    worker=new Worker(new URL('./navigation.worker.ts',import.meta.url),{type:'module'})
    worker.onerror=reset
    worker.onmessage=({data})=>pending.get(data.id)?.(data.result)
  }
  const id=++next
  return new Promise(resolve=>{
    const timeout=setTimeout(reset,30000)
    pending.set(id,value=>{clearTimeout(timeout);pending.delete(id);resolve(value)})
    worker!.postMessage({id,scope,path,body,terms,warm,functions})
  })
}

// Body extraction takes the pinned source already read by the viewer. No
// name lookup or cached symbol list can provide a function ownership edge.
export async function workerBodies(path:string,body:string){
  return (await ask('',path,body,undefined,false,true))?.functions
}

// The viewer has just obtained this exact list from the native host. Keep a
// single background read outstanding and stop issuing requests on pin changes.
export function warmNavigation(pin:Pin,paths:readonly string[],read:Read){
  if(!native()||!paths.length)return
  const scope=key(pin)
  const session={paths:new Set(paths),read}
  sessions.set(scope,session)
  const active=()=>sessions.get(scope)===session
  async function run(){
    for(const path of paths){
      if(!active())return
      if(/\.(?:png|jpe?g|gif|ico|webp|woff2?|ttf|pdf|wasm|zip|gz|mp[34]|so|dylib|dll|exe)$/i.test(path))continue
      if(await ask(scope,path,undefined,undefined,true))continue
      await new Promise(resolve=>setTimeout(resolve,20))
      if(!active())return
      try{
        const file=await read(path)
        if(!active())return
        if(!file.image)await ask(scope,path,file.body,undefined,true)
      }catch(error){
        const code=error instanceof Error?error.message:error
        if(code==='FORBIDDEN'||code==='STALE')return
      }
    }
  }
  const timer=setTimeout(()=>void run().catch(()=>{}),450)
  return ()=>{
    clearTimeout(timer)
    if(active())sessions.delete(scope)
    if(!sessions.size)reset()
  }
}

export async function enrichFile(pin:Pin,file:FileEntry){
  if(!native())return
  const parsed=await ask(key(pin),file.name,file.md)
  if(!parsed?.rows.length)return
  const symbols:ExtractedSymbol[]=[...file.symbols??[]]
  const occupied=new Set(symbols.map(row=>row.line+':'+row.column))
  const lines=file.md.split('\n')
  for(const {name,line,column,kind} of parsed.rows){
    if((kind!=='call'&&kind!=='declaration')||occupied.has(line+':'+column)||
      !lines[line-1]?.startsWith(name,column-1))continue
    symbols.push({symbol:name,line,column,kind,provenance:parsed.tree?'tree-sitter':'syntax',indexed:false})
  }
  if(symbols.length!==(file.symbols?.length??0))return {...file,symbols}
}

// Only refine positions that triai_usages returned for the current grant.
// Cached coordinates can never add a path, a snippet, or a published fact.
export async function refineNavigation(pin:Pin,symbol:string,result:Result,signal:AbortSignal):Promise<Result>{
  const scope=key(pin),session=sessions.get(scope)
  if(!native()||!session)return result
  const groups=new Map<string,number[]>()
  const items=result.items.slice()
  items.forEach((hit,i)=>{
    if(hit.indexed||!session.paths.has(hit.path))return
    const group=groups.get(hit.path)??[]
    group.push(i);groups.set(hit.path,group)
  })
  const queue=groups.entries()
  // Prioritize cold hits over the passive tree traversal. No unbounded IPC fan-out.
  let coldReads=0
  async function resolveFile(){
    while(session&&sessions.get(scope)===session){
      signal.throwIfAborted()
      const next=queue.next()
      if(next.done)return
      const [path,indices]=next.value
      let parsed=await ask(scope,path,undefined,[symbol])
      if(!parsed&&!signal.aborted&&sessions.get(scope)===session&&coldReads<4){
        coldReads++
        const file=await session.read(path).catch(()=>undefined)
        if(file&&!file.image&&!signal.aborted&&sessions.get(scope)===session)
          parsed=await ask(scope,path,file.body,[symbol])
      }
      if(!parsed)continue
      const known=new Map(parsed.rows.map(r=>[r.line+':'+r.column,r]))
      for(const i of indices){
        const hit=items[i],row=known.get(hit.line+':'+hit.column)
        if(row?.name===symbol&&hit.text.startsWith(symbol,hit.column-1)&&
           ['declaration','call','occurrence'].includes(row.kind))items[i]={...hit,kind:row.kind}
      }
    }
  }
  await Promise.all([resolveFile(),resolveFile()])
  return {...result,items}
}
