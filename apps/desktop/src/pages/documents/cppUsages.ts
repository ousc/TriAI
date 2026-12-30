import type {Result,Usage} from './Usages'
import type {FileEntry} from './library'
import type {Site} from './usageBody'
import {resolveLocal} from './callBinding'
import {grammarFor} from './grammarMap'
import {sourceTokens} from './sourceTokens'

const cpp=(path:string)=>grammarFor(path)==='cpp'||/\.h$/i.test(path)
const key=(p:{line?:number;column?:number})=>p.line+':'+p.column

// Explicitly scoped spellings are navigation hints only. Never treat an object
// expression as a type, or conflate member access with a namespace qualifier.
function qualified(hit:Usage,symbol:string){
  if(hit.kind==='occurrence'||!cpp(hit.path))return
  const tokens=sourceTokens(hit.path,hit.text)
  let i=tokens.findIndex(t=>t.column===hit.column&&t.name===symbol)
  if(i<2||tokens[i+1]?.name!=='(')return
  const parts:string[]=[]
  while(tokens[i-1]?.name==='::'){
    const name=tokens[i-2]?.name
    if(!name||!/^[_\p{ID_Start}][_\p{ID_Continue}]*$/u.test(name))return
    parts.unshift(name)
    i-=2
  }
  if(!parts.length||['.','->'].includes(tokens[i-1]?.name))return
  return parts.join('::')
}

export function filterCppUsages(result:Result,file:FileEntry,site:Site):Result{
  if(!cpp(file.name)||!site.line||!site.column)return result
  const local=result.items.filter(h=>h.path===file.name)
  const selected=local.find(h=>key(h)===key(site))
  if(!selected)return {...result,items:[]}
  // The callable resolver has no evidence about a type or a data member.
  const token=sourceTokens(file.name,file.md)
  const at=token.findIndex(t=>t.line===site.line&&t.column===site.column&&t.name===site.symbol)
  if(at<0)return {...result,items:[]}
  if(token[at+1]?.name!=='(')return result
  const heads=local.filter(h=>h.kind==='declaration').map(h=>({...h,name:site.symbol}))
  const target=(h:Usage)=>h.kind==='declaration'?h:h.kind==='call'?
    resolveLocal(file,{line:h.line,column:h.column,symbol:site.symbol},heads):undefined
  const bound=target(selected)
  const scope=qualified(selected,site.symbol)
  return {...result,items:result.items.filter(h=>{
    if(h===selected)return true
    const other=h.path===file.name?target(h):undefined
    if(bound&&other)return key(bound)===key(other)
    return !!scope&&qualified(h,site.symbol)===scope
  })}
}
