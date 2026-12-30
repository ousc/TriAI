import {grammarFor} from './grammarMap'
import {parseSymbols} from './parseSymbols'
import {isSourcePath,symbolOccurrences} from './sourceTargets'
import type {Occurrence} from './grammarSymbols'

type RecordRow={rows:Occurrence[];partial:boolean;tree:boolean}
type Input={id:number;scope:string;path:string;body?:string;terms?:string[];warm?:boolean;functions?:boolean}

// Derived locations only. A cache hit cannot authorize a read or promote a binding.
let db:Promise<IDBDatabase>|undefined
function store(){
  return db??=new Promise<IDBDatabase>((resolve,reject)=>{
    const open=indexedDB.open('triai-navigation',1)
    open.onupgradeneeded=()=>open.result.createObjectStore('locations')
    open.onerror=open.onblocked=()=>reject(Error('STORAGE_UNAVAILABLE'))
    open.onsuccess=()=>resolve(open.result)
  })
}
async function access(key:string[],write?:RecordRow):Promise<RecordRow|undefined>{
  const index=await store()
  return new Promise((resolve,reject)=>{
    const tx=index.transaction('locations',write?'readwrite':'readonly')
    const table=tx.objectStore('locations')
    const op=write?table.put(write,key):table.get(key)
    tx.oncomplete=()=>resolve(write??op.result)
    tx.onabort=()=>reject(Error('STORAGE_UNAVAILABLE'))
  })
}
async function extract(path:string,body:string):Promise<RecordRow>{
  if(body.length>2_000_000)return {rows:[],partial:true,tree:false}
  const parsed=await parseSymbols(path,body).catch(()=>undefined)
  if(parsed)return {rows:parsed.items,partial:parsed.partial,tree:true}
  if(isSourcePath(path)){
    const status={truncated:false}
    const rows=symbolOccurrences(path,body,status)
    return {rows,partial:status.truncated,tree:false}
  }
  // A text mention has no call semantics.
  const rows:Occurrence[]=[]
  const lines=body.split('\n')
  for(let i=0;i<lines.length;i++){
    for(const m of lines[i].matchAll(/[$_\p{ID_Start}][$\u200c\u200d\p{ID_Continue}]*/gu)){
      if(rows.length>=50000)return {rows,partial:true,tree:false}
      if(m[0].length<=256)rows.push({name:m[0],line:i+1,column:m.index+1,kind:'occurrence'})
    }
  }
  return {rows,partial:false,tree:false}
}
async function serve({scope,path,body,terms,warm,functions}:Input){
  if(functions&&body!==undefined){
    const parsed=await parseSymbols(path,body,true)
    if(!parsed)return
    return {tree:true,partial:parsed.partial,rows:[],functions:parsed.rows}
  }
  const key=[['cpp','c'].includes(grammarFor(path)??'')?'syntax-3':'syntax-2',scope,path]
  let record=await access(key).catch(()=>undefined)
  if(!record&&body!==undefined){
    record=await extract(path,body)
    await access(key,record).catch(()=>{})
  }
  if(!record)return
  const {tree,partial,rows}=record
  const requested=terms&&new Set(terms)
  return {tree,partial,rows:warm?[]:rows.filter(r=>requested?requested.has(r.name):r.kind!=='occurrence')}
}
self.onmessage=({data}:MessageEvent<Input>)=>{
  void serve(data).then(result=>self.postMessage({id:data.id,result}),()=>self.postMessage({id:data.id}))
}
