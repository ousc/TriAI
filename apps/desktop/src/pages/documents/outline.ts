import {sourceTokens} from './sourceTokens'
export type OutlineEntry={name:string;kind:string;line:number;column:number}
export type Token=Omit<OutlineEntry,'kind'>
const identifier=/^[$_\p{ID_Start}][$\p{ID_Continue}]*$/u
const types=new Map([['class','类'],['struct','结构体'],['interface','接口'],['enum','枚举'],['trait','接口'],['type','类型'],['record','类'],['protocol','接口'],['actor','类'],['typealias','类型'],['union','联合体']])
const controls=new Set('if else for while switch catch case do return throw typeof new delete sizeof alignof alignas decltype static_assert assert noexcept requires try yield await match break continue'.split(' '))

export type OutlineContext={tokens:Token[];index:number;owner?:OutlineEntry;open?:number;close?:number}
export function isSourcePath(path:string){
  return /[.](?:cj|ets|[cm]?[jt]sx?|c|cc|cxx|cpp|c\+\+|h|hh|hpp|hxx|inl|ipp|tpp|ixx|cppm|m|mm|cs|rs|java|kts?|go|pyi?|swift|dart|scala|php|rb|sh|bash|zsh)$/i.test(path)
}
export function outline(path:string,body:string,details?:Map<OutlineEntry,OutlineContext>,tokens?:Token[]):OutlineEntry[]{
  if(body.length>2_000_000||!isSourcePath(path))return []
  const cpp=/[.](?:c|cc|cxx|cpp|c\+\+|h|hh|hpp|hxx|inl|ipp|tpp|ixx|cppm|m|mm)$/i.test(path)
  const shell=/\.(?:sh|bash|zsh)$/i.test(path)
  const ruby=/\.rb$/i.test(path)
  const scala=/\.scala$/i.test(path)
  const script=/[.](?:ets|[cm]?[jt]sx?)$/i.test(path)
  const go=/\.go$/i.test(path)
  const kotlin=/\.kts?$/i.test(path)
  const python=/\.pyi?$/i.test(path)
  const swift=/\.swift$/i.test(path)
  const managed=/\.(?:java|cs|dart)$/i.test(path)
  const objc=/\.mm?$/i.test(path)
  const cj=/[.]cj$/i.test(path)
  const list=tokens ?? sourceTokens(path,body)
  const at=(i:number)=>list[i]?.name??''
  const result:OutlineEntry[]=[]
  const parens:number[]=[],pairs=new Map<number,number>()
  for(let i=0;i<list.length;i++){
    if(at(i)==='(')parens.push(i)
    if(at(i)===')'&&parens.length)pairs.set(parens.pop()!,i)
  }
  const reverse=new Map([...pairs].map(([left,right])=>[right,left]))
  function generics(i:number){
    if((go||python)&&at(i)==='['){
      let depth=0
      for(let j=i;j<i+256&&j<list.length;j++){
        if(at(j)==='[')depth++
        if(at(j)===']'&&!--depth)return j+1
      }
    }
    if(at(i)!=='<')return i
    let depth=0
    for(let j=i;j<i+256&&j<list.length;j++){
      if(at(j)==='<')depth++
      if(at(j)==='>'&&!--depth)return j+1
      if([';','{','}'].includes(at(j)))break
    }
    return i
  }
  if(python){
    const stack:{indent:number;entry:OutlineEntry}[]=[]
    for(let i=0;i<list.length;i++){
      if(at(i)!=='def' && at(i)!=='class')continue
      const pos=i+1
      if(!identifier.test(at(pos)))continue
      const indent=list[at(i-1)==='async'?i-1:i].column
      while(stack.length && stack[stack.length-1].indent>=indent)stack.pop()
      const owner=stack.at(-1)?.entry
      const open=generics(pos+1),close=pairs.get(open)
      if(at(i)==='def'&&close===undefined)continue
      const entry={...list[pos],kind:at(i)==='class'?'类':owner?.kind==='类'?'方法':'函数'}
      result.push(entry)
      details?.set(entry,{tokens:list,index:pos,owner:owner?.kind==='类'?owner:undefined,open,close})
      stack.push({indent,entry})
    }
    return result
  }
  const namedTypes=new Map<string,OutlineEntry>()
  let objcOwner:OutlineEntry|undefined
  let receiver:OutlineEntry|undefined
  const scopes:string[]=[]
  const owners:(OutlineEntry|undefined)[]=[]
  let nextOwner:OutlineEntry|undefined
  let pending=''
  for(let i=0;i<list.length;i++){
    const name=at(i),prev=at(i-1),next=at(i+1)
    if(name==='{'){scopes.push(pending);owners.push(nextOwner);nextOwner=undefined;pending='';continue}
    if(name==='}'){scopes.pop();owners.pop();nextOwner=undefined;pending='';continue}
    if(name===';'){nextOwner=undefined;pending='';continue}
    if(cpp&&(name==='namespace'||name==='extern'&&next==='#literal')){pending='#namespace';continue}
    if(name==='impl'||name==='extend'||swift&&name==='extension'){
      const base=generics(i+1)
      pending=at(base)
      nextOwner=namedTypes.get(pending)
      continue
    }
    if(objc&&prev==='@' && ['interface','implementation','protocol','end'].includes(name)){
      objcOwner=undefined
      if(name!=='end' && identifier.test(next)){
        const entry={...list[i+1],kind:name==='protocol'?'接口':'类'}
        objcOwner=entry
        result.push(entry)
        details?.set(entry,{tokens:list,index:i+1})
        i++
      }
      continue
    }
    if(objc&&objcOwner&&prev===')' && ['+','-'].includes(at((reverse.get(i-1)??0)-1)) && identifier.test(name)){
      const entry={...list[i],kind:'方法'}
      result.push(entry)
      details?.set(entry,{tokens:list,index:i,owner:objcOwner})
      continue
    }
    let extension=false
    if(kotlin && (prev==='.'||prev==='>')){
      for(let k=i-2;k>=0&&k>=i-64;k--){
        if(at(k)==='fun'){extension=true;break}
        if(['{','}',';','(',')','='].includes(at(k)))break
      }
    }
    if(!identifier.test(name)||controls.has(name)||prev==='.'&&!extension||prev==='->'||prev==='@')continue
    const type=go && prev==='type' ? (next==='struct'?'结构体':next==='interface'?'接口':'类型') : types.get(prev)
    if(type&&!(prev==='enum'&&name==='class')&&(!cpp||!['<',','].includes(at(i-2)))){
      if(cpp&&identifier.test(next)&&next!=='final')continue
      if(prev==='type'&&!go&&at(generics(i+1))!=='=')continue
      const entry={...list[i],kind:type}
      result.push(entry)
      namedTypes.set(name,entry)
      const open=generics(i+1)
      details?.set(entry,{tokens:list,index:i,owner:owners.at(-1),open,close:pairs.get(open)})
      if((prev!=='type'&&prev!=='typealias')||go&&type!=='类型'){pending=name;nextOwner=entry}
      continue
    }
    const scope=scopes.at(-1)
    const owner=scope==='#namespace'?undefined:scope
    receiver=undefined
    const add=(method=!!owner,open?:number,close?:number)=>{
      const entry={...list[i],kind:method?'方法':'函数'}
      result.push(entry)
      details?.set(entry,{tokens:list,index:i,owner:receiver??owners.at(-1),open,close})
    }
    if(script&&next==='='&&['const','let','var'].includes(prev)){
      const arg=generics(i+(at(i+2)==='async'?3:2))
      const end=pairs.get(arg)??arg
      if(at(arg)==='function'||at(end+1)==='=>')add(false,arg,pairs.get(arg))
      continue
    }
    const open=generics(i+1),close=pairs.get(open)
    if(shell && (prev==='function' || close===open+1 && at(close+1)==='{')){
      add(false,open,close);continue
    }
    if((ruby||scala)&&prev==='def'){add(!!owner,open,close);continue}
    if(close===undefined)continue
    if(go&&prev===')'){
      const left=reverse.get(i-1)
      if(left!==undefined&&at(left-1)==='func'){
        receiver=namedTypes.get(at(i-2))
        add(true,open,close);continue
      }
    }
    if(extension){add(true,open,close);continue}
    if(swift&&name==='init'&&owner){add(true,open,close);continue}
    if(['func','function','fun','fn'].includes(prev)||(prev==='*'&&at(i-2)==='function')){
      add(!!owner,open,close);continue
    }
    if(cj&&((name==='main'&&!scopes.length)||(name==='init'&&owner))&&at(close+1)==='{'){add(!!owner,open,close);continue}
    if(controls.has(prev)||['=',',','(','return','new','!'].includes(prev))continue
    let tail=close+1
    while(['const','noexcept','override','final','&'].includes(at(tail)))tail++
    if(managed&&at(tail)==='throws'){
      for(let n=0;n<128 && tail<list.length && !['{',';','}'].includes(at(tail));n++)tail++
    }
    if(!['{',';',':','->','=','=>'].includes(at(tail)))continue
    if(script){
      if(owner&&(['{',';','}', '*'].includes(prev)||/^(public|private|protected|static|override|get|set|async|abstract)$/.test(prev)||list[i-1]?.line<list[i].line))add(true,open,close)
      continue
    }
    if(!cpp&&!managed)continue
    if(scopes.length&&!scope)continue
    let before=i-1
    while(at(before)==='::'&&identifier.test(at(before-1)))before-=2
    const prefix=at(before)
    if(controls.has(prefix))continue
    if(identifier.test(prefix)||['>','*','&',']'].includes(prefix)||owner===name||prev==='~'||(prev==='::'&&at(i-2)===name)){
      add(!!owner||prev==='::'||prev==='~',open,close)
    }
  }
  return result
}

// Keep type and member headings for syntax not yet represented in the release.
export function fileOutline(file:import('./library').FileEntry):OutlineEntry[]{
  const entries=outline(file.name,file.md)
  if(!file.symbols?.length)return entries
  const byPosition=new Map(entries.map(row=>[row.line+':'+row.column,row]))
  const lines=file.md.split('\n')
  for(const {line,column,symbol,kind,provenance} of file.symbols){
    const key=line+':'+column
    // A generic archived declaration may also be a parameter or variable.
    if(kind==='call' && byPosition.get(key)?.name===symbol)byPosition.delete(key)
    if(kind==='declaration' && provenance==='tree-sitter' && !byPosition.has(key) &&
      identifier.test(symbol) && Number.isSafeInteger(column) && column>0 && lines[line-1]?.startsWith(symbol,column-1)){
      byPosition.set(key,{name:symbol,line,column,kind:'声明'})
    }
  }
  return [...byPosition.values()].sort((a,b)=>a.line-b.line||a.column-b.column)
}
