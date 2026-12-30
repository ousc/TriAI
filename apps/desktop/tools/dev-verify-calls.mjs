// A source-level call shape does not establish overload resolution, actual
// include search order, emitted machine code or runtime execution.
import {createHash} from 'node:crypto'
import {createRequire} from 'node:module'
import {readFile} from 'node:fs/promises'
import {Language,Parser} from 'web-tree-sitter'

const resolve=createRequire(import.meta.url).resolve
let ready
async function load(){
  const wasmBinary=await readFile(resolve('web-tree-sitter/tree-sitter.wasm'))
  await Parser.init({wasmBinary})
  const lang=await Language.load(await readFile(resolve('@lumis-sh/wasm-cpp/tree-sitter-cpp.wasm')))
  return new Parser().setLanguage(lang)
}
const field=(node,key)=>node.childForFieldName(key)
const line=node=>node.startPosition.row+1
const nodes=(root,type)=>root.descendantsOfType(type).filter(Boolean)
const skip=reason=>({reason})
function scopedName(node){
  const segments=[]
  let member=false
  for(let p=node.parent;p;p=p.parent){
    if(['namespace_definition','class_specifier','struct_specifier','union_specifier'].includes(p.type)){
      const name=field(p,'name')?.text
      if(!name||!/^\w+(?:::\w+)*$/.test(name))return
      if(p.type!=='namespace_definition')member=true
      segments.unshift(name)
    }else if(['compound_statement','lambda_expression','ERROR'].includes(p.type))return
  }
  return {scope:segments.join('::'),member}
}
function signature(node,member){
  const params=field(node,'parameters')
  if(!params||node.hasError)return
  let parent=node.parent
  while(parent&&['pointer_declarator','reference_declarator','parenthesized_declarator'].includes(parent.type))parent=parent.parent
  if(!parent||!['declaration','field_declaration','function_definition'].includes(parent.type))return
  if(member&&!parent.namedChildren.some(c=>c?.type==='storage_class_specifier'&&c.text==='static'))return
  if(parent.parent?.type==='template_declaration'||params.text.includes('...'))return
  const parts=params.namedChildren.filter(c=>c&&c.type!=='comment')
  let min=0,max=0
  for(const part of parts){
    if(part.type==='parameter_declaration'){
      if(parts.length===1&&part.text.trim()==='void')break
      if(min!==max)return
      min++
    }else if(part.type!=='optional_parameter_declaration')return
    max++
  }
  return {min,max,params:params.text.replace(/\s+/g,' ')}
}
function evidence(root,target,name,from,to){
  const split=name.lastIndexOf('::'),scope=name.slice(0,split),id=name.slice(split+2)
  const paths=nodes(root,'preproc_include').flatMap(node=>{
    const path=field(node,'path')
    if(!path||node.hasError||line(node)>=from.start)return []
    const m=path.text.match(/^(?:"([\w.+/-]+)"|<([\w.+/-]+)>)$/)
    const rel=m?.[1]||m?.[2]
    if(!rel?.includes('/')||rel.split('/').some(p=>!p||p==='.'||p==='..'))return []
    return to.path===rel||to.path==='include/'+rel||to.path.endsWith('/include/'+rel)?[rel]:[]
  })
  if(!paths.length)return skip('调用之前没有直接引用目标头文件的路径')
  const calls=nodes(root,'call_expression').filter(c=>{
    const fn=field(c,'function')
    return fn?.type==='qualified_identifier'&&line(fn)===from.start&&fn.text===name
  })
  if(calls.length!==1||calls[0].hasError)return skip('该行缺少唯一且语法完整的限定调用')
  const args=field(calls[0],'arguments')
  if(!args||args.text.includes('...'))return skip('实参数量依赖参数包或无法确定')
  const count=args.namedChildren.filter(n=>n&&n.type!=='comment').length
  const defs=[]
  for(const node of nodes(target,'function_declarator')){
    const fn=field(node,'declarator')
    if(fn?.text!==id)continue
    const enclosing=scopedName(node.parent)
    if(enclosing?.scope!==scope)continue
    defs.push({line:line(fn),shape:signature(node,enclosing.member)})
  }
  const selected=defs.filter(d=>d.line===to.start)
  if(selected.length!==1)return skip('目标行的声明与调用限定名或所属作用域不一致')
  const shape=selected[0].shape
  if(!shape)return skip('目标声明的参数、模板或静态成员资格无法核实')
  const fits=s=>s.min<=count&&count<=s.max
  if(!fits(shape))return skip(`调用有 ${count} 个实参，该声明接受 ${shape.min}–${shape.max} 个`)
  const others=defs.filter(d=>d!==selected[0]&&(!d.shape||fits(d.shape)))
  if(others.length){
    const lines=[selected[0],...others].map(d=>'L'+d.line).join('、')
    return skip(`${name} 在目标头文件有重载（${lines}），仅凭 ${count} 个实参无法排除其他声明`)
  }
  return {claim:`源码直接包含 ${paths[0]} 并写有 ${name} 调用，${count} 个实参与该头文件中 ${name}${shape.params} 的参数数量范围一致`}
}
function pinned(text,pin){
  if(typeof text!=='string'||!Number.isSafeInteger(pin.start)||pin.start<1||pin.end!==pin.start)return false
  if(pin.digest!==undefined&&createHash('sha256').update(text).digest('hex')!==pin.digest)return false
  const source=text.split('\n')[pin.start-1]?.replace(/\r$/,'')
  return !!source?.trim()&&(pin.excerpt===undefined||pin.excerpt===source)
}
export async function assessCall(row,read){
  const {from,to,kind,claim}=row
  if(kind!=='call'||!from?.repo||!to?.repo||!from.commit||!to.commit||from.repo===to.repo||
     !/\.(?:cc|cpp|cxx|C|h|hh|hpp|hxx)$/.test(from.path)||!/\.(?:h|hh|hpp|hxx)$/.test(to.path))
    return skip('缺少跨仓 C++ 调用与头文件位置')
  const name=claim?.match(/^([A-Za-z_]\w*(?:::[A-Za-z_]\w*)+)\(\)$/)?.[1]
  if(!name)return skip('缺少作用域限定名')
  const source=await read(from),header=await read(to)
  if(!pinned(source,from)||!pinned(header,to))return skip('提交中的文件或行内容与证据不一致')
  const parser=await (ready??=load())
  let a,b
  try{
    a=parser.parse(source+'\n')
    b=parser.parse(header+'\n')
    if(!a||!b)return skip('无法解析完整 C++ 语法树')
    return evidence(a.rootNode,b.rootNode,name,from,to)
  }finally{a?.delete();b?.delete()}
}
export async function verifyCall(row,read){
  if(row.kind==='call')return (await assessCall(row,read)).claim
}
