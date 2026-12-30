// S04 navigation only. Matching C source signatures cannot witness a linked
// artifact, a loaded instance, layout, ownership, or execution (R31).
const ident=/^[A-Za-z_]\w*$/
const scalar=new Map(Object.entries({
 void:'void',Unit:'void',bool:'bool',_Bool:'bool',Bool:'bool',
 float:'f32',double:'f64',Float32:'f32',Float64:'f64',f32:'f32',f64:'f64',
 int:'c_int',c_int:'c_int',char:'c_char',c_char:'c_char',CString:'*c_char',
 size_t:'usize',usize:'usize',c_void:'void',
}))
for(const n of [8,16,32,64])for(const p of ['i','u']){
 const name=p+n
 for(const key of [name,(p==='i'?'Int':'UInt')+n,(p==='i'?'int':'uint')+n+'_t'])scalar.set(key,name)
}
function abiType(text){
 let t=text.trim().replace(/\b(?:const|mut)\b/g,'').replace(/\s/g,'')
 if(t.length>256)return
 let pointers=''
 while(t.startsWith('*')||t.endsWith('*')||/^CPointer<.*>$/.test(t)){
  pointers+='*'
  t=t.startsWith('*')?t.slice(1):t.endsWith('*')?t.slice(0,-1):t.slice(9,-1)
 }
 if(scalar.has(t))return pointers+scalar.get(t)
}
function signature(args,ret,c){
 const result=abiType(ret)
 if(!result)return
 const params=[]
 if(args.trim()&&!(c&&args.trim()==='void'))for(const arg of args.split(',')){
  const type=c?abiType(arg)??abiType(arg.replace(/\b[A-Za-z_]\w*\s*$/,'')):abiType(arg.match(/^\s*\w+\s*:\s*(.+)$/)?.[1]??'')
  if(!type||type==='void')return
  params.push(type)
 }
 return '('+params.join(',')+')->'+result
}

// Retain only explicit ABI names and attribute literals. Strings are consumed
// as one token so embedded examples can never introduce declarations.
function* tokens(body,language){
 const re=/\s+|\/\/[^\n]*|\/\*|\w+|->|./gy
 let line=1,start=0,disabled=0
 while(re.lastIndex<body.length){
  const m=re.exec(body)
  if(!m)return
  const index=m.index
  let value=m[0]
  if(value==='/*'){
   let depth=1
   const comments=/\/\*|\*\//g
   comments.lastIndex=re.lastIndex
   while(depth){
    const next=comments.exec(body)
    if(!next)return
    if(next[0]==='*/')depth--
    else if(language==='Rust'||language==='CJ')depth++
   }
   re.lastIndex=comments.lastIndex
   value=''
  }else if(value==='#'&&language.startsWith('C')&&language!=='CJ'){
   let end=index
   do{end=body.indexOf('\n',end+1)}while(end>=0&&body[end-1]==='\\')
   if(end<0)return
   const directive=body.slice(index,end)
   if(disabled&&/^#\s*if(?:def|ndef)?\b/.test(directive))disabled++
   else if(disabled&&/^#\s*endif\b/.test(directive))disabled--
   else if(disabled===1&&/^#\s*else\b/.test(directive))disabled=0
   else if(/^#\s*if\s+0\s*$/.test(directive))disabled=1
   re.lastIndex=end
   value=''
  }else if(value==='r'&&language==='Rust'&&/^#*"/.test(body.slice(re.lastIndex,re.lastIndex+258))){
   const quote=body.indexOf('"',re.lastIndex)
   const suffix='"'+body.slice(re.lastIndex,quote)
   const end=body.indexOf(suffix,quote+1)
   if(end<0)return
   re.lastIndex=end+suffix.length
   value='?'
  }else if(value==='R'&&language==='C++'&&body[re.lastIndex]==='"'){
   const open=body.indexOf('(',re.lastIndex)
   if(open<0||open-re.lastIndex>18)return
   const suffix=')'+body.slice(re.lastIndex+1,open)+'"'
   const end=body.indexOf(suffix,open+1)
   if(end<0)return
   re.lastIndex=end+suffix.length
   value='?'
  }else if(value==='"'||value==="'"||value==='`'){
   if(language==='Rust'&&value==="'"&&/^\w/.test(body[re.lastIndex])&&body[re.lastIndex+1]!=="'"){
    value='?'
   }else{
    let end=re.lastIndex
    while(end<body.length&&body[end]!==value)end+=body[end]==='\\'?2:1
    if(end>=body.length)return
    value=body.slice(index,end+1)
    re.lastIndex=end+1
    if(!/^"\w+"$/.test(value))value='?'
   }
  }
  if(!disabled&&value&&!/^\s|^\/\//.test(value))yield {value,line,column:index-start+1}
  for(let j=index;j<re.lastIndex;j++)if(body[j]==='\n'){line++;start=j+1}
 }
}

export function extractFFI(path,body){
 const ext=path.split('.').pop()
 const language=ext==='rs'?'Rust':ext==='cj'?'CJ':ext==='c'||ext==='h'?'C':/^(?:C|cpp|cxx|cc|hpp|hxx|hh)$/.test(ext)?'C++':''
 if(!language)return []
 if(language==='Rust'&&!body.includes('extern')||language==='CJ'&&!body.includes('foreign')&&!body.includes('@C'))return []
 const out=[],scope=[]
 let seq=[],skip=false
 function read(end){
  const open=seq.findIndex((t,i)=>t.value==='('&&ident.test(seq[i-1]?.value??'')&&seq[i-1]?.value!=='unsafe')
  if(open<1)return
  const close=seq.findIndex((t,i)=>i>open&&t.value===')')
  if(close<0)return
  const {value:name,line,column}=seq[open-1]
  const prefix=seq.slice(0,open-1).map(t=>t.value).join(' ')
  let args=seq.slice(open+1,close).map(t=>t.value).join(' ')
  if(language==='Rust')args=args.replace(/,$/,'')
  const tail=seq.slice(close+1).map(t=>t.value).join(' ')
  const role=end==='{'?'export':'import'
  if(end==='}'&&language!=='CJ')return
  let symbol=name,ret
  if(language==='CJ'){
   if(!/\bfunc$/.test(prefix)||/\b(?:Java|ObjC|ForeignName)\b/.test(prefix))return
   if(role==='import'?scope.at(-1)!=='foreign'&&!/\bforeign func$/.test(prefix):!/@ C\b/.test(prefix))return
   if(!tail.startsWith(': '))return
   ret=tail.slice(2)
  }else if(language==='Rust'){
   if(!/\bfn$/.test(prefix)||/\bcfg_attr\b/.test(prefix))return
   if(role==='import'?scope.at(-1)!=='extern':!(/extern "C" fn$/.test(prefix)&&/\b(?:no_mangle|export_name)\b/.test(prefix)))return
   const key=role==='import'?'link_name':'export_name'
   const alias=prefix.match(new RegExp('\\b'+key+' = "([a-zA-Z_]\\w*)"'))
   if(prefix.includes(key)&&!alias)return
   if(alias)symbol=alias[1]
   if(tail&&!tail.startsWith('-> '))return
   ret=tail.slice(3)||'void'
  }else{
   if(tail||/\b(?:static|inline|typedef)\b/.test(prefix))return
   if(language==='C++'&&scope.at(-1)!=='extern'&&!/^extern "C" /.test(prefix))return
   if(role==='import'&&!/^extern /.test(prefix)&&scope.at(-1)!=='extern')return
   if(language==='C'&&!args)return // unspecified C prototype
   ret=prefix.replace(/^extern (?:"C" )?/,'')
  }
  const sig=signature(args,ret,language==='C'||language==='C++')
  if(sig)out.push({name,symbol,line,column,role,abi:'C',signature:sig,language})
 }
 for(const tok of tokens(String(body),language)){
  const {value}=tok
  const active=!scope.length||scope.at(-1)!=='body'
  if(language==='CJ'&&active&&seq.length&&seq.at(-1).line!==tok.line&&seq.some(t=>t.value===')')&&seq.some(t=>t.value==='func')&&value!=='{'&&value!==':'){
   if(!skip)read(';')
   seq=[];skip=false
  }
  if(value==='{'||value==='}'||value===';'){
   if(active&&!skip&&seq.length)read(value)
   if(value==='{'){
    const marker=seq.slice(-2).map(t=>t.value).join(' ')
    scope.push(!active?'body':marker==='extern "C"'?'extern':seq.at(-1)?.value==='foreign'?'foreign':'body')
   }else if(value==='}')scope.pop()
   seq=[];skip=false
  }else if(active&&!skip){
   if(seq.length>=512)skip=true
   else seq.push(tok)
  }
 }
 if(language==='CJ'&&!skip&&seq.length)read(';')
 return out
}

export function matchFFI(a,b){
 return a.role!==b.role&&a.language!==b.language&&a.abi==='C'&&b.abi==='C'&&
  a.symbol===b.symbol&&!!a.signature&&a.signature===b.signature
}
export function* ffiLinks(active,other){
 if(!active.ffi?.length||!other.ffi?.length)return
 const byName=new Map()
 for(const item of other.ffi){
  if(!byName.has(item.symbol))byName.set(item.symbol,[])
  byName.get(item.symbol).push(item)
 }
 for(const a of active.ffi)for(const b of byName.get(a.symbol)??[]){
  if(!matchFFI(a,b))continue
  const outgoing=a.role==='import'
  yield {direction:outgoing?'outgoing':'incoming',kind:'FFI',evidence:'candidate',
   sourceLine:outgoing?a.line:b.line,line:outgoing?b.line:a.line,symbol:a.symbol}
 }
}
