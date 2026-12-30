import type { FileEntry } from './library'
import { sourceTokens, type SourceToken as Head } from './sourceTokens'

// A declaration lookup is only a seed. Require the exact member position, an
// explicit type edge and a matching instantiated signature in the pinned files.
type Parsed={names:string[];tokens:Head[];positions:Map<string,number>;parent:number[]}
const cache=new WeakMap<FileEntry,Parsed>()
const ident=/^[$_\p{ID_Start}][$\p{ID_Continue}]*$/u
const kinds=['interface','protocol','trait','class','struct','impl','extension','enum','actor','object','record']
const cpp=/^(?:h|hpp|cc|hh|cpp|cxx|hxx|ipp|tpp)$/
function language(path:string){
  const ext=path.split('.').pop()?.toLowerCase()??''
  return cpp.test(ext)?'cpp':/^(?:tsx?|mts|cts)$/.test(ext)?'ts':ext
}
function parse(file:FileEntry){
  const prev=cache.get(file)
  if(prev)return prev
  const tokens=sourceTokens(file.name,file.md)
  const positions=new Map<string,number>(),parent:number[]=[],stack:number[]=[]
  const names=tokens.map(({name,line,column},i)=>{
    positions.set(line+':'+column,i)
    parent.push(stack.at(-1)??-1)
    if(name==='{')stack.push(i)
    if(name==='}')stack.pop()
    return name
  })
  const result={tokens,positions,parent,names}
  cache.set(file,result)
  return result
}
function endOf(a:string[],start:number,left:string,right:string){
  let level=0
  for(let i=start;i<a.length;i++){
    if(a[i]===left)level++
    if(a[i]===right&&!--level)return i
  }
  return -1
}
function parts(a:string[]){
  if(!a.length)return []
  const result:string[][]=[]
  let start=0,depth=0
  for(let i=0;i<a.length;i++){
    if(['(','[','<'].includes(a[i]))depth++
    if([')',']','>'].includes(a[i]))depth--
    if(depth===0&&a[i]===','){result.push(a.slice(start,i));start=i+1}
  }
  if(start<a.length)result.push(a.slice(start))
  return result
}
function args(a:string[],start:number){
  if(a[start]!=='<'||a[start+1]===':')return {list:[] as string[][],next:start}
  const end=endOf(a,start,'<','>')
  if(end<0)return
  return {list:parts(a.slice(start+1,end)),next:end+1}
}
function parameter(p:string[],lang:string){
  const eq=p.indexOf('=')
  if(eq>=0)p=p.slice(0,eq)
  const colon=p.indexOf(':')
  if(colon!==-1){
    const label=lang==='swift'?p[0]:p.includes('!')?p[0]+'!':p.includes('?')?'?':''
    return [label,...p.slice(colon+1)]
  }
  if(lang==='rs'&&p.at(-1)==='self')return p
  if(lang==='php')return p.slice(0,-1)
  if(p[0]==='final')p=p.slice(1)
  if(lang==='cpp'&&(p.length===1||!ident.test(p.at(-1)!)||p.at(-2)==='::'))return p
  if(p.length<2||!ident.test(p.at(-1)!))return []
  return p.slice(0,-1)
}
function describe(file:FileEntry,head:Head){
  const lang=language(file.name)
  const {tokens,names:a,positions,parent}=parse(file)
  const i=positions.get(head.line+':'+head.column)
  if(i===undefined||a[i]!==head.name||a[i+1]!=='(')return
  if(lang==='py')return pythonMember(parse(file),i)
  if(lang==='go')return goMember(parse(file),i)
  const open=parent[i]
  if(open<0)return
  let k=open-1
  while(k>=0&&!kinds.includes(a[k])&&!['{','}',';'].includes(a[k]))k--
  if(k<0||!kinds.includes(a[k]))return
  const kind=a[k]
  const rust=lang==='rs'&&kind==='impl'
  let typePos=k+1
  if(rust){
    const generics=args(a,typePos)
    if(!generics)return
    typePos=generics.next
  }
  const owner=a[typePos]
  if(!owner||!ident.test(owner))return
  const generic=args(a,typePos+1)
  if(!generic)return
  const bases:string[][]=[]
  if(rust){
    const marker=a.slice(typePos,open).indexOf('for')
    if(marker<=0)return
    bases.push(a.slice(typePos,typePos+marker))
  }else{
    let start=generic.next
    if(a[start]==='(')start=endOf(a,start,'(',')')+1
    if(!start)return
    const header=a.slice(start,open)
    const limit=header.indexOf('where')
    if(limit>=0)header.length=limit
    if(header[0]==='<'&&header[1]===':')header.shift()
    if(['extends','implements',':','with'].includes(header[0])){
      const rest=header.slice(1).map(x=>['extends','implements','with','&'].includes(x)?',':x)
      for(const b of parts(rest))bases.push(b.filter(x=>!['public','protected','private','virtual'].includes(x)))
    }
  }
  const end=endOf(a,i+1,'(',')')
  if(end<0)return
  const params=parts(a.slice(i+2,end)).map(p=>parameter(p,lang))
  let first=i
  while(first>open+1&&!['{','}',';'].includes(a[first-1])&&tokens[first-1].line===head.line)first--
  const prefix=a.slice(first,i)
  if(prefix.some(x=>['.','=','return','new','=>','('].includes(x)))return
  const trailing=['cj','kt','kts','swift','scala','rs','ts','ets','php'].includes(lang)
  if(['cj','kt','kts','swift','scala','rs','php'].includes(lang)&&!['func','fun','def','fn','function'].includes(a[i-1]))return
  let ret=trailing?[]:prefix.filter(x=>!['public','private','protected','static','abstract','virtual','override','final','internal','async','extern'].includes(x))
  let j=end+1
  if([':', '->'].includes(a[j])){
    const from=++j
    while(j<a.length&&tokens[j].line===tokens[from]?.line&&!['{','}',';','=','=>'].includes(a[j]))j++
    ret=a.slice(from,j)
  }
  const constant=a[j]==='const'
  while(['const','override','final','noexcept'].includes(a[j]))j++
  const pure=lang==='cpp'&&prefix.includes('virtual')&&a[j]==='='&&a[j+1]==='0'
  const contract=['interface','protocol','trait'].includes(kind)||pure||prefix.includes('abstract')||
    (lang==='dart'&&a[k-1]==='abstract'&&a[j]===';')
  const body=a[j]==='{'||a[j]==='=>'||(!pure&&a[j]==='=')
  return {owner,lang,bases,generic:rust?[]:generic.list,contract,body,params,ret,constant,static:prefix.includes('static')}
}
export function interfaceAt(file:FileEntry,head:Head):string|undefined{
  const member=describe(file,head)
  return member?.contract&&!member.body?member.owner:undefined
}
function packageName(file:FileEntry){
  const {names:a,tokens}=parse(file)
  const start=a.findIndex(x=>x==='package'||x==='namespace')
  if(start<0)return ''
  let end=start+1
  while(end<a.length&&tokens[end].line===tokens[start].line&&(ident.test(a[end])||['.','::','\\'].includes(a[end])))end++
  return a.slice(start+1,end).join('')
}
function visible(base:FileEntry,other:FileEntry,name:string,qualifier:string){
  const pkg=packageName(base)
  if(qualifier)return pkg!==''&&pkg===qualifier
  if(base.name===other.name)return true
  const {names:a,tokens}=parse(other)
  if(pkg){
    if(pkg===packageName(other))return true
    return a.some((v,i)=>{
      if(!['import','using','use'].includes(v))return false
      let j=i+1
      while(j<a.length&&tokens[j].line===tokens[i].line&&a[j]!==';')j++
      const path=a.slice(i+1,j).join('')
      return [pkg,pkg+'.'+name,pkg+'.*',pkg+'\\'+name].includes(path)
    })
  }
  if(language(base.name)==='ts'){
    const lines=other.md.split('\n')
    return a.some((v,i)=>{
      if(v!=='import')return false
      const from=a.indexOf('from',i+1)
      if(from<0||a[from+1]!=='#literal'||!a.slice(i+1,from).includes(name))return false
      const token=tokens[from+1]
      const path=/^['"](\.[^'"]+)['"]/.exec(lines[token.line-1].slice(token.column-1))?.[1]
      if(!path)return false
      const dir=other.name.split('/').slice(0,-1)
      for(const part of path.split('/'))if(part==='..')dir.pop();else if(part!=='.')dir.push(part)
      return dir.join('/').replace(/\.[cm]?[jt]sx?$/,'')===base.name.replace(/\.[cm]?[jt]sx?$/,'')
    })
  }
  return base.name.split('/').slice(0,-1).join('/')===other.name.split('/').slice(0,-1).join('/')
}
export function implementsMethod(base:FileEntry,head:Head,other:FileEntry,target:Head):boolean{
  if(head.name!==target.name||language(base.name)!==language(other.name))return false
  const decl=describe(base,head),impl=describe(other,target)
  if(!decl?.contract||decl.body||!impl?.body||decl.static!==impl.static||decl.constant!==impl.constant||
     decl.params.length!==impl.params.length||[...decl.params,...impl.params].some(p=>!p.join('')))return false
  for(const b of impl.bases){
    let n=0
    while(['.','::','\\'].includes(b[n+1]))n+=2
    if(b[n]!==decl.owner||!visible(base,other,decl.owner,b.slice(0,n? n-1:0).join('')))continue
    const concrete=args(b,n+1)
    if(!concrete||concrete.list.length!==decl.generic.length)continue
    const tail=b.slice(concrete.next)
    if(tail.length&&(tail[0]!=='('||endOf(tail,0,'(',')')!==tail.length-1))continue
    const map=new Map(decl.generic.map((p,i)=>[p[0],concrete.list[i]]))
    const equal=(a:string[],b:string[])=>a.flatMap(token=>map.get(token)??[token]).join(' ')===b.join(' ')
    if(equal(decl.ret,impl.ret)&&decl.params.every((param,i)=>equal(param,impl.params[i])))return true
  }
  return false
}

// In Python indentation bounds a class body. Only an explicit Protocol, ABC
// or abstractmethod declaration supplies a contract for this navigation.
function pythonMember(parsed:Parsed,i:number){
  const {tokens:t,names:a}=parsed
  if(a[i-1]!=='def')return
  const first=(p:number)=>p===0||t[p-1].line<t[p].line
  const start=a[i-2]==='async'?i-2:i-1
  if(!first(start))return
  let k=start-1
  while(k>=0&&(!first(k)||t[k].column>=t[start].column))k--
  if(k<0||a[k]!=='class')return
  const owner=a[k+1]
  const parentEnd=a[k+2]==='('?endOf(a,k+2,'(',')'):k+1
  if(!ident.test(owner)||parentEnd<k||a[parentEnd+1]!==':')return
  const bases=parts(a.slice(k+3,parentEnd))
  const end=endOf(a,i+1,'(',')')
  if(end<0)return
  const params=parts(a.slice(i+2,end))
  if(!['self','cls'].includes(params[0]?.[0]))return
  const ret:string[]=[]
  let j=end+1
  if(a[j]==='->'){
    j++
    while(j<a.length&&a[j]!==':'&&t[j].line===t[end].line)ret.push(a[j++])
  }
  if(a[j]!==':')return
  const abstract=a[start-1]==='abstractmethod'
  const protocol=bases.some(b=>['Protocol','typing.Protocol'].includes(b.join('')))
  const stub=a[j+1]==='pass'||a.slice(j+1,j+4).join('')==='...'||a[j+2]==='NotImplementedError'
  const contract=abstract||(stub&&protocol)
  return {lang:'py',owner,bases,params:params.slice(1).map(p=>parameter(p,'py')),generic:[],ret,
    contract,body:!stub&&!abstract&&!!a[j+1],constant:start===i-2,static:params[0][0]==='cls'}
}

// Go interfaces are structural. A single method match cannot establish that
// the complete method set conforms. Require an explicit conformance assertion.
function goMember(parsed:Parsed,i:number){
  const {names:a,parent,tokens:t}=parsed
  const end=endOf(a,i+1,'(',')')
  if(end<0)return
  const open=parent[i]
  const contract=open>=3&&a[open-3]==='type'&&a[open-1]==='interface'
  let owner=a[open-2]
  const bases:string[][]=[]
  if(!contract){
    if(a[i-1]!==')'||open!==-1)return
    const func=a.lastIndexOf('func',i)
    if(func<0||a[func+1]!=='('||endOf(a,func+1,'(',')')!==i-1)return
    owner=a[i-2]
    for(let j=0;j<a.length;j++){
      if(a[j]!=='var'||a[j+1]!=='_'||a[j+3]!=='=')continue
      const rhs=a.slice(j+4,j+11).join('')
      if(rhs==='(*'+owner+')(nil)'||rhs.startsWith('&'+owner+'{}')||rhs.startsWith(owner+'{}')&&a[i-3]!=='*')
        bases.push([a[j+2]])
    }
  }
  if(!owner||!ident.test(owner))return
  const params=parts(a.slice(i+2,end)).map(p=>p.length>1&&ident.test(p[0])&&p[1]!=='.'?p.slice(1):p)
  let j=end+1
  while(j<a.length&&t[j].line===t[end].line&&![';','}','{'].includes(a[j]))j++
  return {owner,bases,params,lang:'go',contract,body:!contract&&a[j]==='{',ret:a.slice(end+1,j),
    constant:false,static:false,generic:[]}
}
