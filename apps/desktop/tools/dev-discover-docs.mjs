import {posix} from 'node:path'

// First pass keeps only chapter anchors and contract identifiers. The second
// reads actual source lines. Never retain a file or the source of a sliced token.
const own=s=>Buffer.from(s).toString()
const doc=/\.(?:md|mdx|markdown|mdown)$/i
const code=/\.(?:cj|c|cc|cpp|cxx|c\+\+|h|hpp|hxx|hh|inc|ipp|td|def|rs|swift|m|mm|kt|kts|scala|java|go|cs|fs|py|rb|ts|tsx|js|jsx|ets|php|dart|lua|zig|exs?|jl|hs|sh|pl|sql|r|pas|d|vb|proto)$/i
const norm=s=>s.normalize('NFKC').replace(/[*_`]/g,'').replace(/\s+/gu,' ').trim().toLowerCase()
const clause=/(?:应当|必须|不允许|不能|不得|禁止|要求|需要|当|如果|否则|默认|发生|产生|抛出|定义|条件|结果|错误|异常|参见|详见|\b(?:must|shall|should|when|unless|throws?|requires?|error|if|default|defined|described|see)\b)/iu
const typeName=/\b(?:[A-Z][a-z0-9]+){2,}[A-Za-z0-9_]*\b/g
const option=/--[a-z][a-z0-9]*(?:-[a-z0-9]+)+\b/g
function point(file,n){
  return {repo:file.repo,commit:file.commit,path:file.path,start:n,end:n}
}
function link(from,to,kind,claim,status='candidate'){
  return {from,to,kind,claim,status}
}
function* lines(text){
  let start=0,n=0
  while(start<text.length){
    const end=text.indexOf('\n',start)
    const stop=end<0?text.length:end
    if(stop>start&&stop-start<=32768)yield [++n,text.slice(start,stop).replace(/\r$/,'')]
    else n++
    start=stop+1
  }
}
function* markdown(file){
  let fence='',chapter=''
  for(const [n,line] of lines(file.text)){
    const marker=line.trimStart().match(/^(~{3,}|`{3,})/)?.[1]
    if(marker){
      if(!fence)fence=marker
      else if(marker.startsWith(fence)&&line.trim()===marker)fence=''
      continue
    }
    const heading=!fence&&line.match(/^ {0,3}#{1,6}\s+(.+)/)?.[1]
    if(heading){
      const zh=heading.replace(/:en\{.*?\}:/g,'').replace(/:zh\{(.*?)\}:/g,'$1').trim()
      const en=heading.match(/:en\{(.*?)\}:/)?.[1]
      chapter=zh
      yield {n,line,chapter,titles:[zh,en].filter(Boolean)}
    }else yield {n,line,chapter,fenced:!!fence}
  }
}
function addUnique(map,key,target){
  // A duplicate is ambiguous even when the printed names are identical.
  if(!map.has(key))map.set(key,target)
  else if(map.get(key)?.path!==target.path||map.get(key)?.start!==target.start)map.set(key,null)
}
function indexOfDoc(file){return JSON.stringify([file.repo,file.commit,posix.dirname(file.path)])}
const key=(scope,title)=>JSON.stringify([scope,title])
const number=path=>posix.basename(path).match(/^Chapter_([0-9]+|Appendix_BNF)(?:_|\.)/i)?.[1]?.toLowerCase()
function indexTitle(index,file,title,n){
  const name=own(norm(title))
  if(!name||name.length>180)return
  const where=point(file,n)
  addUnique(index.byFile,key(file.path,name),where)
  if(number(file.path))addUnique(index.byChapter,key(number(file.path),name),where)
  addUnique(index.byTitle,name,where)
  // A one-word section like Definition, Examples or Implementation is
  // navigable via its explicit anchor but never evidence of a shared topic.
  if(!(/[\u3400-\u9fff]/u.test(name)?name.length>=4:
    name.length>=10&&/[a-z]{3,}[- ]+[a-z]{3,}/i.test(name)))return
  if(/^(?:使用示例|语法定义|基本概念|使用说明|注意事项|详细说明|example |introduction |how to )/.test(name))return
  const prefix=name.slice(0,3)
  if(!index.prefix.has(prefix))index.prefix.set(prefix,new Set())
  index.prefix.get(prefix).add(name)
}
function* explicit(index,file,line){
  for(const m of line.matchAll(/\[([^\]\n]{1,180})\]\(([^)\s]{1,500})\)/gu)){
    const label=norm(m[1])
    let href
    try{href=decodeURIComponent(m[2])}catch{continue}
    const chapter=href.match(/^\*([0-9]+|Appendix_BNF)\*#~$/i)
    if(chapter){
      const target=index.byChapter.get(key(chapter[1].toLowerCase(),label))
      if(target)yield [target,m[1]]
      continue
    }
    if(href==='~'||href==='#~'||href.startsWith('#')){
      const local=href==='~'||href==='#~'?label:norm(href.slice(1).replaceAll('-',' '))
      const target=index.byFile.get(key(file.path,local))
      if(target)yield [target,m[1]]
      continue
    }
    const [path,anchor]=href.split('#')
    if(path==='~'||!anchor||path.includes('/')&&!/^\.\//.test(path))continue
    const name=posix.join(posix.dirname(file.path),path.replace(/\.html$/i,'.md'))
    const target=index.byFile.get(key(name,anchor==='~'?label:norm(anchor.replaceAll('-',' '))))
    if(target&&target.path!==file.path)yield [target,m[1]]
  }
}
function* topics(index,text){
  const line=norm(text)
  for(let i=0;i<line.length-2;i++){
    const options=index.prefix.get(line.slice(i,i+3))
    if(!options)continue
    for(const name of options){
      if(!line.startsWith(name,i))continue
      if(/^[a-z0-9]/.test(name)&&/[a-z0-9]/.test(line[i-1]??''))continue
      if(/[a-z0-9]$/.test(name)&&/[a-z0-9]/.test(line[i+name.length]??''))continue
      const target=index.byTitle.get(name)
      if(target)yield [target,name]
    }
  }
}
function* chapters(file,index){
  // Distinguish an authored link from an inferred topical relationship.
  const seen=new Set()
  for(const {n,line,titles,fenced,chapter} of markdown(file)){
    if(titles||fenced)continue
    const from=point(file,n)
    const authored=new Set()
    for(const [to,name] of explicit(index,file,line)){
      const id=key(to.path,to.start)
      if(authored.has(id))continue
      authored.add(id)
      yield link(from,to,'章节引用','原文明确指向「'+name+'」章节','verified')
    }
    const plain=line.replace(/\[[^\]]+\]\([^)]+\)/g,' ')
    const rule=/(?:应当|必须|不允许|不能|不得|禁止|要求|如果|否则|默认|抛出|条件|\b(?:must|shall|should|unless|throws?|requires?|if|default)\b)/iu.test(plain)
    if(!rule&&!/\*\*|[「」“”`]/.test(plain))continue
    for(const [to,name] of topics(index,plain)){
      if(to.path===file.path||authored.has(key(to.path,to.start)))continue
      const id=JSON.stringify([chapter,to.path,to.start,rule])
      if(seen.has(id))continue
      seen.add(id)
      yield link(from,to,rule?'条款关联':'术语关联','「'+chapter.slice(0,80)+'」的'+(rule?'条款':'正文')+'提及「'+name+'」')
    }
  }
}
// Exclude examples from implementation evidence, including bundled test
// frameworks. Examples in a specification can still state expected errors.
const fixture=/(?:^|[\/_.-])(?:tests?\d*|testcases?|unittests?\d*|examples?|samples?|fixtures?|demos?|benchmarks?|mock|testsuite|testdata|tutorials?|unittesting)(?:[\/_.-]|$)/i
const placeholder=/^(?:My|Some|Foo|Bar|Custom|Demo|Sample|Mock|Fake|Example|Test|Dummy)[A-Z]/
const specPath=/(?:^|\/)(?:Chapter[_-]|spec(?:ification)?s?(?:[._\/-]|$)|reference\/)/i
const concepts=[
  ['整数转换溢出',/整数|整型|\bintegers?\b/i,/转换|\b(?:casts?|convert\w*|conversion)\b/i,/溢出|超出|overflow|out.of.range/i,/抛出|异常|throws?|exception/i,
    /(?:cast|convert|conversion)\w*(?:integer|int\b)|(?:integer|int)\w*(?:cast|convert)/i,/overflow/i,/throw|raise|exception/i],
  ['除零异常',/除|余数|divis|divide|remainder/i,/零|0|zero/i,/异常|报错|error|throw|exception/i,
    /div(?:ision|ide)?\b|remainder|modulo/i,/==\s*0\b|zero/i,/raise|throw|exception|report/i],
  ['下标越界',/索引|下标|index/i,/越界|超过|范围|out.of.bounds|out.of.range/i,/异常|错误|throw|exception|error/i,
    /index|subscript/i,/length|size|bounds|range/i,/raise|throw|exception/i],
  ['空值解包',/解包|取值|unwrap|getOrThrow/i,/空值|None|Option/i,/异常|抛出|throw|exception/i,
    /unwrap|getOrThrow/i,/None|Option|empty/i,/throw|raise|exception/i],
  ['继承环检查',/循环|环形|cyclic|circular|cycle/i,/继承|inherit|superclass/i,/不能|禁止|错误|error|illegal|must not/i,
    /inherit|superclass|parenttype/i,/cyclic|circular|cycle/i,/diagnos|report|error/i],
  ['重载歧义',/重载|overload/i,/歧义|二义|ambigui/i,/报错|错误|error|illegal|must not/i,
    /overload/i,/ambigu/i,/diagnos|report|error/i],
  ['抽象类实例化',/抽象类|abstract class/i,/实例化|instantiat/i,/禁止|不允许|不能|错误|cannot|error|must not/i,
    /abstract/i,/instantiat|constructor/i,/diagnos|report|error/i],
  ['访问权限检查',/私有|private/i,/可见性|访问|visibility|access/i,/不能|不允许|禁止|错误|cannot|error|must not/i,
    /private/i,/visibility|access/i,/diagnos|report|error/i],
]
function remember(index,file,n,symbol,score){
  if(symbol.length>128||placeholder.test(symbol))return
  const name=own(symbol)
  let refs=index.get(name)
  if(!refs){refs=new Map();index.set(name,refs)}
  // One strong source per repository, not a cartesian product of identical
  // exception names repeated by every API page and every call site.
  const prior=refs.get(file.repo)
  if(!prior||score>prior.score)refs.set(file.repo,{score,from:point(file,n)})
}
// Match the subject and the constraint of a normative sentence against a
// diagnostic actually emitted by the compiler. A message declaration alone
// cannot identify an implementation site.
const modal=/\b(?:cannot|may not|only|without|must|shall|not allowed|not permitted|illegal|forbidden|non-|required|error|prohibited)\b/i
const words=text=>text.toLowerCase().match(/[a-z][a-z0-9]*/g)?.map(w=>({__proto__:null,
  func:'function',functions:'function',param:'parameter',parameters:'parameter',types:'type',
  vars:'variable',var:'variable',variables:'variable',arguments:'argument',members:'member',
  classes:'class',methods:'method',interfaces:'interface',decl:'declaration',declared:'declaration',
  declarations:'declaration',ctor:'constructor',constructors:'constructor',attrs:'attribute',
  initialized:'initialize',initialization:'initialize',implements:'implement',inherits:'inherit',
  named:'named',names:'name',fields:'field',values:'value',properties:'property'
})[w]??w)??[]
const grammar=new Set(words('parse sema lex chir cannot can must should not without may be of at as in have has with an the their a on only is to by for from or and this allowed will use contain accept declare need'))
const generic=new Set(words('function type variable method argument parameter value declaration expression class return name member field interface'))
function indexConstraints(index,file,n,line){
 if(!modal.test(line)||line.length>1500)return
 for(const sentence of line.split(/[.!?;]\s+/)){
  if(!modal.test(sentence))continue
  const terms=new Set(words(sentence))
  const item={terms,sentence,from:point(file,n)}
  for(const term of terms)if(!grammar.has(term)&&!generic.has(term)){
   if(!index.has(term))index.set(term,[])
   index.get(term).push(item)
  }
 }
}
function* diagnosticEdges(index,file,n,line,domains,language){
 if(!language||!line.includes('DiagKind'))return
 for(const [,id] of line.matchAll(/\bDiagKind(?:Refactor)?::((?:parse|sema|lex|chir)_[a-z0-9_]+)/g)){
  if(!/_(?:cannot|must|only|should_not|not_allowed|without|with_body)_?/.test(id))continue
  const terms=[...new Set(words(id).filter(t=>!grammar.has(t)))]
  if(terms.length<3)continue
  const anchor=terms.filter(t=>!generic.has(t)).sort((a,b)=>(index.get(a)?.length??0)-(index.get(b)?.length??0))[0]
  for(const {terms:tokens,sentence,from} of index.get(anchor)??[]){
   if(domains.get(from.repo)!==language||!terms.every(t=>tokens.has(t)))continue
   // Preserve modality. “without arguments” and “with arguments”
   // share the same nouns, as do “static” and “non-static”.
   if(terms.some(t=>sentence.toLowerCase().includes('non-'+t)&&!id.includes('_should_not_be_'+t)))continue
   if(id.includes('_generic_type_')&&!/\bgeneric\s+types?\b/i.test(sentence))continue
   if(/_without_|_with_body/.test(id)&&! /\b(?:without|no|missing|omitted)\b/i.test(sentence))continue
   if(id.includes('_cannot_')&&!/\b(?:cannot|must not|may not|shall not|not allowed)\b/i.test(sentence))continue
   if(id.includes('_must_')&&!/\b(?:must|shall|required)\b/i.test(sentence))continue
   if(id.includes('_must_declare_')&&!/\b(?:explicit|specified|required|must declare)\b/i.test(sentence))continue
   if(id.includes('_should_not_')&&!/\b(?:not|cannot|non-)\b/i.test(sentence))continue
   if(id.includes('_should_not_')&&/\bor\b/i.test(sentence))continue
   yield link(from,point(file,n),'约束诊断','规范限制与编译器诊断分支「'+id+'」对应')
  }
 }
}
function contracts(file,symbols,constraints){
  const spec=specPath.test(file.path)
  for(const {n,line,titles,fenced} of markdown(file)){
    if(!fenced&&spec){
      indexConstraints(constraints,file,n,line)
      for(const [name,...conditions] of concepts){
        if(conditions.slice(0,-3).every(test=>test.test(line)))
          remember(symbols,file,n,'#'+name,Number(/[\u3400-\u9fff]/.test(line)))
      }
    }
    const rule=clause.test(line)
    if(fenced&&!rule||!rule&&!titles&&!line.includes('`'))continue
    const score=Number(rule)*4+Number(!fenced)*2+Number(line.includes('`'))+Number(!!titles)*6
    for(const [name] of line.matchAll(typeName)){
      if(name.length<6||placeholder.test(name))continue
      const exception=/(?:Exception|Error)$/.test(name)
      if(fenced&&!exception)continue
      if(!exception&&!titles&&!/(?:类型|实例|接口|类|结构体|枚举|\b(?:class|instance|interface|struct|type|enum)\b)/i.test(line))continue
      if(line.includes('`'+name)||exception||titles)remember(symbols,file,n,name,score)
    }
    if(!fenced)for(const [name] of line.matchAll(option))remember(symbols,file,n,name,score)
  }
}

// Discard comments and quoted program text before interpreting declarations,
// keeping only directly quoted command options and exception diagnostic names.
function* source(file){
  let block=''
  const script=/\.(?:py|rb|sh|pl|r)$/i.test(file.path)
  for(const [n,raw] of lines(file.text)){
    let out='',i=0
    while(i<raw.length){
      if(block){
        const j=raw.indexOf(block,i)
        if(j<0)break
        i=j+block.length;block='';continue
      }
      const c=raw[i]
      if(c==='/'&&raw[i+1]==='/'||script&&c==='#')break
      if(c==='/'&&raw[i+1]==='*'){block='*/';i+=2;out+=' ';continue}
      if(c==='"'||c==="'"||c==='`'){
        if(script&&raw.startsWith(c.repeat(3),i)){block=c.repeat(3);i+=3;continue}
        const start=++i
        while(i<raw.length&&raw[i]!==c)i+=raw[i]==='\\'?2:1
        const literal=raw.slice(start,i++)
        out+=/^(?:--[a-z0-9-]+|[A-Z]\w*(?:Exception|Error))$/.test(literal)?'"'+literal+'"':'""'
        continue
      }
      const start=i++
      while(i<raw.length&&!'/#"`\''.includes(raw[i]))i++
      out+=raw.slice(start,i)
    }
    if(out.trim())yield [n,out]
  }
}
// A diagnostic of another language is not evidence of the source language.
// Require a language boundary in the implementation itself for normative rules.
function implementationLanguage(file){
 if(/\.cj$/i.test(file.path))return 'cangjie'
 if(/\.ets$/i.test(file.path))return 'arkts'
 if(/(?:^|\/)cangjie(?:\/|\.)/i.test(file.path)||
    /^\s*(?:#\s*include\s*[<"]cangjie\/|(?:using\s+)?namespace\s+Cangjie\b)/m.test(file.text))return 'cangjie'
 if(/^\s*(?:#\s*include\s*[<"]arkts\/|(?:using\s+)?namespace\s+arkts\b)/im.test(file.text))return 'arkts'
}
function languageApiIdentity(file,name){
 const stem=posix.basename(file.path,posix.extname(file.path)).replaceAll('_','').toLowerCase()
 return stem===name.toLowerCase()
}
function* implementations(file,symbols,domains,constraints){
  const seen=new Set()
  const stem=posix.basename(file.path).split('.')[0].replaceAll('_','').toLowerCase()
  const languageApi=/\.(?:cj|ets|ts|rs|java|kt|py|go|swift|cs|scala)$/i.test(file.path)
  const language=implementationLanguage(file)
  const rules=concepts.filter(([name])=>symbols.has('#'+name))
  let recent=[]
  for(const [n,line] of source(file)){
    yield* diagnosticEdges(constraints,file,n,line,domains,language)
    function* emit(name,kind,claim,start=n){
      const refs=symbols.get(name)
      if(!refs||seen.has(kind+name))return
      seen.add(kind+name)
      const to={...point(file,start),end:n}
      for(const {from} of refs.values()){
        if(from.repo===file.repo&&from.commit!==file.commit)continue
        if(from.repo!==file.repo&&domains.has(from.repo)&&domains.get(from.repo)!==language)continue
        // A generic exception in repository tooling is not a cross-project API.
        if(from.repo!==file.repo&&kind==='异常处理'&&
          (!domains.has(from.repo)||!language)&&!languageApiIdentity(file,name))continue
        // Direct type declarations require a source package or file identity.
        if(kind==='API 声明'&&from.repo!==file.repo&&!languageApi)continue
        yield link(from,to,kind,claim)
      }
    }
    const decl=line.match(/^\s*(?:(?:public|protected|export|final|sealed|abstract|open|pub|internal|data|static)\s+)*(?:class|struct|interface|enum|trait|type|record|object)\s+([A-Z]\w*)\b(?!\s*;)/)
    if(decl&&symbols.has(decl[1])){
      const name=decl[1]
      const subtype=/(?:Exception|Error)$/.test(name)&&/(?:<:|extends|:|\()\s*\w*(?:Exception|Error)\b/.test(line)
      if(stem===name.toLowerCase()||subtype)
        yield* emit(name,'API 声明','文档类型与'+(subtype?'异常子类':'同名文件中的类型')+'声明对应「'+name+'」')
    }
    if(/(?:Exception|Error)\b/.test(line)){
      for(const m of line.matchAll(/(?:\b(?:throw|raise)\s+(?:new\s+)?|\b(?:Throw|Raise)|\bReport\w*\([^;"]*")([A-Z]\w*(?:Exception|Error))\b/g)){
        if(/^\s*(?:void|func|def|fn|function)\s/.test(line))continue
        yield* emit(m[1],'异常处理','条款涉及的异常在抛出或诊断路径出现「'+m[1]+'」')
      }
    }
    if(line.includes('--')&&/(?:OPTION|[Oo]ption|[Ff]lag|[Aa]rg|[Ss]witch)/.test(line)){
      for(const [name] of line.matchAll(option))yield* emit(name,'编译选项','参数处理语句引用文档中的选项「'+name+'」')
    }
    if(!rules.length)continue
    if(/^\s*}/.test(line)||recent.length&&n-recent[0][0]>12)recent=[]
    recent.push([n,line.slice(0,600)])
    if(recent.length>9)recent.shift()
    if(!/\b(?:raise|throw)\s+|(?:raise|throw|diagno|report|error)\w*\s*\(/i.test(line))continue
    const context=recent.map(x=>x[1]).join('\n')
    if(!/\b(?:if|when|case|guard|match)\b|\?/.test(context))continue
    for(const rule of rules){
      const [topic,condition,effect]=rule.slice(-3)
      if(!effect.test(line)||!condition.test(context)||!topic.test(context))continue
      const first=recent.findIndex(([,value])=>topic.test(value)||condition.test(value))
      yield* emit('#'+rule[0],'条款实现','「'+rule[0]+'」条款与源码中的操作、判定和异常或诊断处理共同匹配',recent[Math.max(0,first)][0])
    }
  }
}

export async function* discover(files){
  const directories=new Map(),symbols=new Map(),domains=new Map(),constraints=new Map()
  for await(const file of files()){
    if(!doc.test(file.path)||fixture.test(file.path))continue
    const dir=indexOfDoc(file)
    if(!directories.has(dir))directories.set(dir,{byFile:new Map(),byTitle:new Map(),byChapter:new Map(),prefix:new Map()})
    const index=directories.get(dir)
    for(const {n,titles} of markdown(file))if(titles)for(const title of titles)indexTitle(index,file,title,n)
    if(specPath.test(file.path)){
      const syntax=file.text.match(/^(?:```|~~~)(cangjie|cj|arkts|ets)\b/im)
      if(syntax){
        const language=/^(?:cj|cangjie)$/i.test(syntax[1])?'cangjie':'arkts'
        if(!domains.has(file.repo))domains.set(file.repo,language)
        else if(domains.get(file.repo)!==language)domains.set(file.repo,'ambiguous')
      }
    }
    contracts(file,symbols,constraints)
  }
  for await(const file of files()){
    if(fixture.test(file.path))continue
    if(doc.test(file.path)){
      const index=directories.get(indexOfDoc(file))
      if(index)yield* chapters(file,index)
    }else if(code.test(file.path)&&(symbols.size||constraints.size))yield* implementations(file,symbols,domains,constraints)
  }
}
