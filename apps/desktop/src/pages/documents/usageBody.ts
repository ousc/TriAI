import {sourceTokens} from './sourceTokens'
import type { FileEntry } from './library'

export type Site = {symbol:string; line?:number; column?:number}
export type Downstream = {symbol:string; line:number; column:number; path:string}
type Token = {name:string; line:number; column:number}
type Body = {head: Token; calls: Downstream[]}

const word = /^[$_\p{ID_Start}][$\p{ID_Continue}]*$/u
const reserved = new Set(('if else while for do switch case match catch try throw return yield await ' +
  'sizeof alignof alignas offsetof typeof decltype typeid noexcept requires static_assert assert ' +
  'const_cast dynamic_cast static_cast reinterpret_cast operator new delete super this self ' +
  'int bool float double long short char unsigned signed void byte string String synchronized ' +
  'func function fun fn class struct interface enum macro quote unsafe defer with in when').split(' '))

export function bodies(file:FileEntry):Body[] {
  if (!/\.(?:cj|ets|c|cc|cpp|cxx|h|hh|hpp|rs|go|java|kt|ts|js)$/i.test(file.name)) return []
  const list=sourceTokens(file.name,file.md)
  const braces:number[]=[], parens:number[]=[], pairs=new Map<number,number>()
  for(const [i,t] of list.entries()){
    if(t.name==='(')parens.push(i)
    if(t.name==='{')braces.push(i)
    if(t.name===')'||t.name==='}'){
      const open=(t.name===')'?parens:braces).pop()
      if(open===undefined)return []
      pairs.set(open,i)
    }
  }
  if(braces.length||parens.length)return []
  const result:Body[]=[]
  const name=(i:number)=>list[i]?.name ?? ''
  for(let i=0;i<list.length;i++){
    if(!word.test(name(i)) || reserved.has(name(i)) || name(i+1)!=='(')continue
    const end=pairs.get(i+1)
    if(end===undefined)continue
    let prev=i-1
    while(name(prev)==='::' && word.test(name(prev-1)))prev-=2
    const prefix=name(prev)
    const explicit=['func','fun','fn','function'].includes(prefix)
    if (!explicit && (!word.test(prefix) && !['*','&','>'].includes(prefix) ||
        ['if','for','while','switch','return','new','else','throw','match','catch','case'].includes(prefix))) continue
    let open=end+1
    while(['const','noexcept','override','final'].includes(name(open)))open++
    if([':', '->'].includes(name(open))){
      open++
      while(word.test(name(open))||['.', '::','?','&','*','<','>'].includes(name(open)))open++
    }
    if(name(open)!=='{')continue
    const close=pairs.get(open)
    if(close===undefined)continue
    const calls:Downstream[]=[]
    let ambiguous=false
    for(let j=open+1;j<close;j++){
      const t=list[j]
      if(name(j)==='=>' || (name(j)===']' && ['(','{'].includes(name(j+1))) || ['func','fun','fn','function','class','struct'].includes(name(j)) ||
         name(j)==='/' && /\.(?:js|ts|ets)$/.test(file.name)){
        ambiguous=true;break
      }
      if(name(j+1)!=='(' || !word.test(t.name) || reserved.has(t.name) || t.name.length>256)continue
      const stop=pairs.get(j+1)
      if(stop===undefined || name(stop+1)==='{'){ambiguous=true;break}
      if(word.test(name(j-1)) && !['return','throw','await','yield','new','try','defer','else'].includes(name(j-1)))continue
      calls.push({symbol:t.name,line:t.line,column:t.column,path:file.name})
    }
    if(!ambiguous)result.push({head:list[i],calls})
    i=close
  }
  return result
}

export function downstream(rows:Body[],site:Site){
  const hits=rows.filter(({head})=>head.name===site.symbol &&
    (site.line===undefined||head.line===site.line) && (site.column===undefined||head.column===site.column))
  return hits.length===1?hits[0].calls:[]
}
