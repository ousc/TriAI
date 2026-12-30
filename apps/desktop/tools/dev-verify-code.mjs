// Verify finite facts about these pinned source ranges only. The inventory
// (including uniqueness across pins) belongs to discovery. Two excerpts cannot
// establish which include path, overload, ABI or image a build actually used.
import {createHash} from 'node:crypto'
import {extractFFI,matchFFI} from './dev-ffi.mjs'

const cpp=/\.(?:h|hh|hpp|hxx|inc|ipp|cc|cpp|cxx|c|cu|mm?)$/i
const header=/\.(?:h|hh|hpp|hxx|inc|ipp)$/i
const entries=new Map()
let retained=0
function parse(text){
  if(entries.has(text))return entries.get(text)
  // Leave the offsets intact and redact even string contents in the structural
  // view. Literal values are checked separately at the same source positions.
  const code=text.replace(/\/\/(?:\\\r?\n|[^\n])*|\/\*[\s\S]*?(?:\*\/|$)|R"([\w]{0,16})\([\s\S]*?\)\1"|"""[\s\S]*?(?:"""|$)|"(?:\\[\s\S]|[^"\\\n])*"|'(?:\\.|[^'\\\n])+'/g,
    m=>m.replace(/[^\n]+/g,s=>' '.repeat(s.length)))
  const lines=text.split('\n'),live=code.split('\n')
  const view={lines,live,code,text}
  // Bound the number of retained lines as well as the number of characters.
  const cost=text.length*4+lines.length*128
  if(cost<=8*1024*1024){
    while(entries.size>=64||retained+cost>8*1024*1024){
      const old=entries.keys().next().value
      retained-=entries.get(old).cost
      entries.delete(old)
    }
    view.cost=cost
    entries.set(text,view)
    retained+=cost
  }
  return view
}
function range(pin,text){
  if(typeof text!=='string'||!Number.isSafeInteger(pin.start)||!Number.isSafeInteger(pin.end)||
    pin.start<1||pin.end<pin.start)return
  const file=parse(text)
  if(pin.end>file.lines.length)return
  if(pin.digest!==undefined&&(file.digest??=createHash('sha256').update(text).digest('hex'))!==pin.digest)return
  const raw=file.lines.slice(pin.start-1,pin.end).join('\n')
  if(!raw.trim()||pin.excerpt!==undefined&&pin.excerpt!==raw.replace(/\r(?=\n|$)/g,''))return
  return {file,raw,code:file.live.slice(pin.start-1,pin.end).join('\n'),pos:pin.start-1}
}
function includeAt(file,i,path){
  const m=file.lines[i].match(/^[ \t]*#[ \t]*include[ \t]*(?:"([\w.+/-]+)"|<([\w.+/-]+)>)[ \t]*(?:\/\/.*)?\r?$/)
  if(!m||!/^\s*#\s*include\b/.test(file.live[i]))return
  const name=m[1]||m[2]
  if(!name.includes('/')||name.split('/').some(p=>!p||p==='.'||p==='..'))return
  if(path===name||path.endsWith('/include/'+name)||path==='include/'+name)return name
}
function only(list){return list.length===1?list[0]:undefined}
function typeUse(a,b,name){
  if(!/^[A-Za-z_]\w*(?:::[A-Za-z_]\w*)+$/.test(name))return
  const parts=name.split('::'),id=parts.pop()
  if(parts.length!==1)return
  const namespace=parts[0]
  const declarations=[...b.file.code.matchAll(/\b(?:class|struct|union|enum(?:\s+class)?)\s+(?:[A-Z_]+\s+)*([A-Za-z_]\w*)\s*(?:final\s*)?(?::(?!:)[^{};]*)?\{/g)]
  const decl=only(declarations.filter(m=>m[1]===id))
  if(!decl||b.file.code.slice(0,decl.index).split('\n').length!==b.pos+1)return
  const stack=[]
  for(const m of b.file.code.slice(0,decl.index).matchAll(/\bnamespace\s+(\w+)\s*\{|[{}]/g)){
    if(m[0]==='}'){if(!stack.length)return;stack.pop()}
    else stack.push(m[1])
  }
  if(stack.length!==1||stack[0]!==namespace)return
  if(![...a.code.matchAll(/(?<![\w:])\w+::\w+(?![\w:])/g)].some(m=>m[0]===name))return
  return `源码显式使用 ${name}，所列头文件在 ${namespace} 命名空间定义该类型`
}
async function intrinsic(a,b,claim,from,read){
  const m=claim.match(/^(\w+) · @Intrinsic (std\.(\w+))\.(\w+)(?: · ([\w./+-]+):(\d+))?$/)
  if(!m)return
  const [,opcode,pkg,group,symbol,headerPath,headerLine]=m
  const imports=[...b.file.code.matchAll(/^\s*(?:public\s+)?package\s+([\w.]+)\s*$/gm)]
  if(only(imports)?.[1]!==pkg)return
  const fn=b.code.match(/^\s*@Intrinsic\s+(?:(?:public|private|internal|unsafe)\s+)*func\s+(\w+)\s*[<(]/)
  if(fn?.[1]!==symbol||!b.code.trimStart().startsWith('@Intrinsic')||!b.code.split('\n')[0].includes('@Intrinsic')||fn[0].split('\n').length!==b.code.split('\n').length)return
  if([...b.file.code.matchAll(/\bfunc\s+(\w+)\s*[<(]/g)].filter(f=>f[1]===symbol).length!==1)return
  const pair=a.code.match(/^\s*\{\s*(\w+)\s*,\s*(\w+)\s*\}\s*,?\s*$/)
  if(pair?.[2]!==opcode)return
  const key=pair[1]
  const maps=[...a.file.code.matchAll(/\b(?:unordered_)?map\s*<\s*std::string\s*,\s*IntrinsicKind\s*>\s*(\w+)IntrinsicMap\s*=\s*\{([^;]*)\}\s*;/g)]
  const map=only(maps.filter(v=>v[1].toLowerCase()===group))
  if(!map)return
  const row=only([...map[2].matchAll(/\{\s*(\w+)\s*,\s*(\w+)\s*\}/g)].filter(v=>v[1]===key))
  if(!row||row[2]!==opcode)return
  const offset=map.index+map[0].indexOf('{')+1+row.index
  if(a.file.code.slice(0,offset).split('\n').length!==a.pos+1)return
  const included=path=>a.file.lines.some((_,i)=>i<a.pos&&includeAt(a.file,i,path))
  // Read only files named by a real, earlier include in this exact revision.
  const dependency=async path=>{
    if(!path.startsWith('include/')||!header.test(path)||!included(path))return
    const text=await read({...from,path})
    if(typeof text==='string')return parse(text)
  }
  const names=headerPath?await dependency(headerPath):a.file
  if(!names)return
  const keys=file=>[...file.code.matchAll(/\b(?:const|constexpr)\s+(?:std::string|auto)\s+(\w+)\s*=/g)].filter(v=>v[1]===key)
  if(headerPath&&keys(a.file).length)return
  const decl=only(keys(names))
  if(!decl||(!headerPath&&decl.index>=map.index))return
  if(headerPath&&names.code.slice(0,decl.index).split('\n').length!==Number(headerLine))return
  const value=names.text.slice(decl.index+decl[0].length).match(/^\s*"(\w+)"\s*;/)
  if(value?.[1]!==symbol)return

  // Check the package identity independently. Some revisions register two
  // lookup tables. They must agree in both directions for the same package.
  const tables=[...a.file.code.matchAll(/\b(?:PACKAGE_MAP|packageMap)\s*=\s*\{([^;]*)\}\s*;/g)]
  if(!tables.length)return
  const tableName=map[1]+'IntrinsicMap'
  let packageKey
  for(const table of tables){
    const pairs=[...table[1].matchAll(/\{\s*(\w+)\s*,\s*(\w+)\s*\}/g)]
    const match=only(pairs.filter(p=>p[2]===tableName))
    if(!match||packageKey&&match[1]!==packageKey)return
    packageKey=match[1]
    if(!only(pairs.filter(p=>p[1]===packageKey)))return
  }
  const paths=new Set()
  a.file.lines.forEach((raw,i)=>{
    const name=raw.match(/^[ \t]*#[ \t]*include\s*["<]([\w./+-]*\/ConstantsUtils\.h)[">]/)?.[1]
    if(name&&i<a.pos&&includeAt(a.file,i,'include/'+name))paths.add('include/'+name)
  })
  const constantsPath=only([...paths])
  if(!constantsPath)return
  const constants=await dependency(constantsPath)
  if(!constants)return
  const packageDecl=only([...constants.code.matchAll(/\bconstexpr\s+const\s+char\s+(\w+)\s*\[\s*\]\s*=/g)].filter(v=>v[1]===packageKey))
  if(!packageDecl)return
  const packageValue=constants.text.slice(packageDecl.index+packageDecl[0].length).match(/^\s*"([\w.]+)"\s*;/)
  if(packageValue?.[1]!==pkg)return
  return `${pkg} 的 ${tableName} 将「${symbol}」映射到 ${opcode}，该包声明了 @Intrinsic 函数 ${symbol}`

}
function requestedType(a,b,claim,kind){
  const fn=only([...a.raw.matchAll(/\b((?:Get|Find|Lookup)(Struct|Class|Interface|Enum)(?:Type|Def|Decl))\s*\(\s*"([\w.]+)"\s*,\s*"(\w+)"\s*\)/g)]
    .filter(m=>a.code.startsWith(m[1],m.index)))
  if(!fn||claim!==fn[3]+'.'+fn[4]||(fn[2]==='Interface')!==(kind==='protocol'))return
  const pkg=only([...b.file.code.matchAll(/^\s*(?:public\s+)?package\s+([\w.]+)\s*$/gm)])
  const decl=b.code.match(/^\s*public\s+(?:(?:open|sealed|abstract)\s+)*(class|interface|struct|enum)\s+(\w+)\b/)
  if(pkg?.[1]!==fn[3]||decl?.[1]!==fn[2].toLowerCase()||decl[2]!==fn[4])return
  return `${fn[1]} 指定了包 ${fn[3]} 和类型 ${fn[4]}，该包声明了 public ${decl[1]} ${fn[4]}`
}
function namedExternal(a,b,claim){
  const call=only([...a.raw.matchAll(/\b(CallIntrinsicFunction|dlsym|getOrInsertFunction|GetOrCreateFunction)\s*\(\s*(?:[^,;"\n]{1,240},\s*)?"(\w+)"\s*[,)]/g)]
    .filter(m=>a.code.startsWith(m[1],m.index)))
  if(!call||claim!=='extern "C" · '+call[2])return
  const decl=b.raw.match(/^\s*extern\s+"C"\s+(?:[\w:*&]+\s+){1,6}(\w+)\s*\(/)
  if(decl?.[1]!==call[2]||!/^\s*extern\s/.test(b.code))return
  const matches=[...b.file.code.matchAll(/\bextern\s+(?:[\w:*&]+\s+){1,6}(\w+)\s*\(/g)].filter(m=>m[1]===call[2])
  if(matches.length!==1)return
  return `${call[1]} 显式传入符号「${call[2]}」，目标文件声明了 extern "C" ${call[2]}`
}
function abi(a,b,from,to,claim){
  const read=(source,pin,role)=>only(extractFFI(pin.path,source.file.text)
    .filter(x=>x.role===role&&x.line===pin.start))
  const x=read(a,from,'import'),y=read(b,to,'export')
  if(!x||!y||!matchFFI(x,y)||claim!==`C ABI · ${x.symbol} ${x.signature}`)return
  return `${x.language} 导入与 ${y.language} 定义使用相同的 C 符号 ${x.symbol}，规范化签名均为 ${x.signature}`
}
export async function verifyCode(row,read){
  const {from,to,kind,claim}=row
  if(!from?.repo||!to?.repo||from.repo===to.repo||!from.commit||!to.commit||!from.path||!to.path||to.end-to.start>32||
     typeof claim!=='string'||from.start!==from.end||!['include','type','protocol','ffi'].includes(kind))return
  const a=range(from,await read(from))
  if(!a)return
  const b=range(to,await read(to))
  if(!b)return
  if(kind==='protocol'&&claim.includes('@Intrinsic ')&&cpp.test(from.path)&&to.path.endsWith('.cj'))return intrinsic(a,b,claim,from,read)
  if(to.start!==to.end)return
  if(kind==='ffi'&&claim.startsWith('C ABI · '))return abi(a,b,from,to,claim)
  if(!cpp.test(from.path))return
  if(kind==='ffi'&&cpp.test(to.path))return namedExternal(a,b,claim)
  if((kind==='type'||kind==='protocol')&&to.path.endsWith('.cj'))return requestedType(a,b,claim,kind)
  if(!header.test(to.path))return
  if(kind==='include'){
    const name=includeAt(a.file,a.pos,to.path)
    if(name&&claim==='#include '+name&&b.file.live.findIndex(x=>x.trim())===b.pos)
      return `源码直接写明 #include ${name}，与目标头文件的相对路径一致`
  }
  if(kind==='type'&&a.file.lines.some((_,i)=>i<a.pos&&includeAt(a.file,i,to.path)))return typeUse(a,b,claim)
}
