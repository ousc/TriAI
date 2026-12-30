import type {FileEntry} from './library'
import {sourceTokens,type SourceToken} from './sourceTokens'
import {grammarFor} from './grammarMap'

type Location={line:number;column:number}
type Call=Location&{symbol:string}
const word=/^[$_\p{ID_Start}][$\p{ID_Continue}]*$/u
const script=new Set(['typescript','javascript','tsx'])
const cache=new WeakMap<FileEntry,ReturnType<typeof scan>>()

// All lookups use exact source coordinates. Keep quoted paths only on literal
// tokens so a comment or string containing an import cannot license an edge.
function scan(file:FileEntry){
  const tokens=sourceTokens(file.name,file.md)
  const lines=file.md.split('\n')
  const names=tokens.map(t=>t.name)
  function at(p:Location){return tokens.findIndex(t=>t.line===p.line&&t.column===p.column)}
  function literal(i:number){
    if(names[i]!=='#literal')return ''
    const t=tokens[i]
    return /^(["'])([^"'\\\r\n]+)\1/.exec(lines[t.line-1].slice(t.column-1))?.[2]??''
  }
  // Only simple top-level imports. Ignore conditional, nested and star imports.
  const imports:string[]=[]
  let depth=0
  const owners:string[]=[]
  const scopes:string[][]=[]
  for(const [i,t] of tokens.entries()){
    if(!depth&&(!/\.pyi?$/.test(file.name)||t.column===1)&&['import','package','from','use','using','namespace'].includes(t.name)){
      let end=i+1
      while(tokens[end]?.line===t.line&&names[end]!==';')end++
      const text=names.slice(i,end).map((n,j)=>n==='#literal'?JSON.stringify(literal(i+j)):n).join(' ')
      if(!text.startsWith('from ')||text.includes(' import '))imports.push(text.replace(/\s*(\.|::)\s*/g,'$1'))
    }
    if(t.name==='{'){
      let j=i-1
      while(j>=0&&![';','{','}','(',')'].includes(names[j])&&!['class','interface','struct','object','trait','enum','namespace','impl','contract'].includes(names[j]))j--
      owners.push(j>=0&&word.test(names[j])?names[j+1]:'')
      depth++
    }
    if(t.name==='}'){owners.pop();depth--}
    if(names[i+1]==='(')scopes[i]=owners.slice()
  }
  return {names,tokens,at,literal,imports,scopes}
}
function info(file:FileEntry){
  let data=cache.get(file)
  if(!data){data=scan(file);cache.set(file,data)}
  return data
}
function args(list:string[],i:number){
  if(list[i+1]!=='(')return
  let depth=0,part:string[]=[]
  const result:string[][]=[]
  for(let j=i+2;j<list.length;j++){
    const n=list[j]
    if(n===')'&&depth===0){
      if(part.length)result.push(part)
      return result
    }
    if(n===','&&!depth){if(!part.length)return;result.push(part);part=[];continue}
    if(['(','{','['].includes(n))depth++
    if([')','}',']'].includes(n))depth--
    if(depth<0)return
    part.push(n)
  }
}
function relative(file:string,path:string){
  const parts=file.split('/').slice(0,-1)
  for(const bit of path.split('/')){
    if(bit==='..'){if(!parts.length)return;parts.pop()}
    else if(bit&&bit!=='.')parts.push(bit)
  }
  return parts.join('/')
}
function shadowed(names:string[],id:string,call:number){
  return names.some((n,i)=>i!==call&&n===id&&(
    ['let','var','const','class','function','def','func','fn','fun','val','type'].includes(names[i-1])||
    ['=',':','=>'].includes(names[i+1])||names[i-1]==='as'&&names[i-2]!=='*'||
    (['(',','].includes(names[i-1])&&[',',')'].includes(names[i+1])&&names[i-2]!=='import')||
    (word.test(names[i-1]??'')&&[';',')',','].includes(names[i+1])&&!['import','from','return','use','static'].includes(names[i-1]))
  ))
}

// Match explicit module identity first. This predicate cannot prove a runtime
// dispatch. The caller must still reject multiple matching declarations.
export function importedTarget(file:FileEntry,site:Call,other:FileEntry,head:SourceToken):boolean{
  if(file.name===other.name||head.name!==site.symbol||!word.test(site.symbol))return false
  const lang=grammarFor(file.name)??(file.name.endsWith('.cj')?'cj':'')
  const dst=grammarFor(other.name)??(other.name.endsWith('.cj')?'cj':'')
  if(!lang||!(lang===dst||lang==='cpp'&&dst==='c'&&other.name.endsWith('.h')||script.has(lang)&&script.has(dst)))return false
  const src=info(file),target=info(other)
  const i=src.at(site),j=target.at(head),n=src.names,d=target.names
  if(i<0||j<0||n[i]!==site.symbol||d[j]!==head.name)return false
  const actual=args(n,i),formal=args(d,j)
  if(!actual||!formal||actual.length!==formal.length)return false
  for(const [k,value] of actual.entries()){
    const param=formal[k]
    const type=param.includes(':')?param[param.indexOf(':')+1]:param[0]
    const kind=/^(?:string|String|str)$/.test(type)?'string':
      /^(?:Boolean|bool|Bool|boolean)$/.test(type)?'bool':
      /^(?:number|int|long|short|double|float|[iuf]\d+|U?Int\d*|Float\d*)$/.test(type)?'number':undefined
    const literal=value.length===1&&value[0]==='#literal'?'string':
      value.length===1&&/^(?:true|false|True|False)$/.test(value[0])?'bool':
      /^-?\d+(?:\.\d+)?$/.test(value.join(''))?'number':undefined
    if(kind&&literal&&kind!==literal)return false
  }
  const scopes=target.scopes[j]
  if(!scopes||scopes.some(s=>!s))return false
  let start=i
  while(start>=2&&['.','::'].includes(n[start-1])&&word.test(n[start-2]))start-=2
  if(['.','::','->','?'].includes(n[start-1])||shadowed(n,n[start],start)&&!(lang==='java'&&i>start))return false
  const receiver=start===i?'':n.slice(start,i-1).join('')
  const symbol=head.name
  const prefix=d.slice(Math.max(0,j-10),j).join(' ').split(/[{};]/).at(-1)??''
  if(/\bprivate\b/.test(prefix))return false
  if(lang==='c'||lang==='cpp'||lang==='objc'){
    if(!/\.(?:h|hpp|hh|hxx|ipp|inl)$/i.test(other.name))return false
    // An out-of-class specialization has an explicit owner outside its lexical scopes.
    const qualifiers:string[]=[]
    for(let k=j-1;d[k]==='::';k-=2){
      if(!d[k-1]||!word.test(d[k-1]))return false
      qualifiers.unshift(d[k-1])
    }
    if(receiver!==[...scopes,...qualifiers].join('::')||receiver&&n[i-1]!=='::')return false
    // sourceTokens normally skips preprocessor lines. A second tokenization
    // with directives visible prevents matching commented-out includes.
    const visible=sourceTokens('directives.ts',file.md)
    const lines=file.md.split('\n')
    let nested=0
    for(const [k,t] of visible.entries()){
      if(t.line>=site.line)break
      if(t.name!=='#'||visible[k-1]?.line===t.line)continue
      const directive=visible[k+1]?.name
      if(['if','ifdef','ifndef'].includes(directive))nested++
      if(directive==='endif')nested--
      if(nested||directive!=='include')continue
      const path=/^\s*#\s*include\s*"([^"]+)"/.exec(lines[t.line-1])?.[1]
      if(path&&relative(file.name,path)===other.name)return true
    }
    return false
  }
  if(script.has(lang)||lang==='solidity'||lang==='dart'){
    if(scopes.length||!word.test(d[j-1])||d[j-1]!=='function'&&lang!=='dart')return false
    if(script.has(lang)&&! /\bexport\b/.test(prefix))return false
    const matches=src.imports.filter(item=>{
      const path=/"([^"]+)"$/.exec(item)?.[1]
      if(!path||!path.startsWith('./')&&!path.startsWith('../'))return false
      const resolved=relative(file.name,path)
      if(!resolved)return false
      const base=other.name.replace(/\.(?:[cm]?[jt]sx?|ets)$/,'')
      if(resolved!==other.name&&!(script.has(lang)&&(resolved===base||resolved+'/index'===base)))return false
      if(lang==='dart')return !receiver&&!symbol.startsWith('_')
      if(receiver)return item==='import * as '+receiver+' from "'+path+'"'
      if(/\bdefault\b/.test(prefix))return item==='import '+symbol+' from "'+path+'"'
      const names=/^import \{ (.+?) \} from /.exec(item)?.[1]
      return !!names?.split(' , ').includes(symbol)
    })
    return matches.length===1
  }
  if(lang==='go'){
    // Go's import path is not a filesystem suffix. Without go.mod we can
    // still identify package peers in the exact same source directory.
    const pkg=target.imports.find(s=>s.startsWith('package '))
    return !receiver&&!scopes.length&&d[j-1]==='func'&&!!pkg&&src.imports.includes(pkg)&&
      file.name.split('/').slice(0,-1).join('/')===other.name.split('/').slice(0,-1).join('/')&&
      (!other.name.endsWith('_test.go')||file.name.endsWith('_test.go'))
  }
  if(lang==='python'){
    if(d[j-1]!=='def'||target.tokens[j-1].column!==1)return false
    const module=other.name.replace(/\.pyi?$/,'').replace(/\/__init__$/,'').replaceAll('/','.')
    return src.imports.some(line=>receiver?receiver===module&&line==='import '+module:
      line==='from '+module+' import '+symbol)
  }
  if(lang==='rust'){
    if(scopes.length||d[j-1]!=='fn'||!prefix.includes('pub')||!file.name.startsWith('src/')||!other.name.startsWith('src/'))return false
    const module='crate::'+other.name.slice(4,-3).replace(/\/mod$/,'').replaceAll('/','::')
    return receiver?receiver===module:src.imports.includes('use '+module+'::'+symbol)
  }
  if(lang==='php'){
    const ns=target.imports.find(s=>s.startsWith('namespace '))?.slice(10)
    return !receiver&&!scopes.length&&d[j-1]==='function'&&!!ns&&
      src.imports.includes('use function '+ns+' \\ '+symbol)
  }
  if(!['java','kotlin','scala','cj','c_sharp'].includes(lang))return false
  const pkg=target.imports.find(s=>s.startsWith(lang==='c_sharp'?'namespace ':'package '))?.split(' ')[1]
  if(!pkg||!pkg.split('.').every(part=>word.test(part)))return false
  const type=(lang==='c_sharp'&&scopes[0]===pkg.split('.')[0]?scopes.slice(1):scopes).join('.')
  const owner=type?pkg+'.'+type:pkg
  if(type&&receiver&&lang==='java'&&src.imports.includes('import '+owner)&&
      /\bpublic\b/.test(prefix)&&!prefix.includes('static')){
    // A qualified receiver must have an explicit, unambiguous declaration
    // in the containing method. Only handle simple typed parameters here.
    const matches=n.flatMap((token,index)=>token===receiver&&n[index-1]===type&&
      ['(',','].includes(n[index-2])&&[',',')'].includes(n[index+1])?[index]:[])
    if(matches.length!==1||matches[0]>=start)return false
    let end=matches[0]+1
    while(end<start&&![')','{','}',';','('].includes(n[end]))end++
    return n[end]===')'&&n[end+1]==='{'&&!n.slice(end+2,start).includes('}')
  }
  if(lang==='java'&&i>start&&shadowed(n,n[start],start))return false
  if(type&&!/\bstatic\b/.test(prefix)){
    if(!['scala','kotlin'].includes(lang)||!d.some((n,k)=>k<j&&n==='object'&&d[k+1]===scopes.at(-1)))return false
  }
  if(!type&&['java','c_sharp'].includes(lang))return false
  if(!receiver){
    if(lang==='c_sharp')return src.imports.includes('using static '+owner)
    return src.imports.includes((lang==='java'?'import static ':'import ')+owner+'.'+symbol)
  }
  return !!type&&(receiver===owner||receiver===type&&src.imports.includes('import '+owner))
}
