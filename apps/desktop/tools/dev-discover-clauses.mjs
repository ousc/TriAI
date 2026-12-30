import {posix} from 'node:path'

// The unit of binding is one revision of one specification, not a token
// dictionary shared between repositories or translations.
const chapter=/(?:^|\/)Chapter_(?:\d+_[^/]+|Appendix_BNF)\.md$/i
const appendix=/(?:^|\/)Chapter_Appendix_BNF\.md$/i
const scope=f=>JSON.stringify([f.repo,f.commit,posix.dirname(f.path)])
const at=(f,start,end=start)=>({repo:f.repo,commit:f.commit,path:f.path,start,end})
const relation=(from,to,kind,claim)=>({from,to,kind,claim,status:'candidate'})

// ANTLR rules can span several lines. Do not terminate on a quoted ';',
// comments or a lexer character class. A partial rule gives no anchor.
function* productions(lines){
  let name,start
  for(const [n,line] of lines){
    const clean=line.replace(/'(?:\\.|[^'\\])*'|\[(?:\\.|[^\]\\])*\]/g,' ').replace(/\/\/.*$/,'').trim()
    if(!name){
      const m=clean.match(/^(?:fragment\s+)?([A-Za-z_]\w*)\s*(:.*)?$/)
      if(!m)continue
      name=m[1];start=n
      if(!m[2])continue
    }
    if(clean.endsWith(';')){
      yield {name,start,end:n}
      name=undefined
    }
  }
}

// Ignore examples, translation mirrors, HTML comments and generated books.
function* structure(file){
  let fence='',grammar=false,english=false,comment=false,lines=[],n=0
  for(const raw of file.text.split('\n')){
    n++
    const line=raw.trim()
    if(fence){
      if(line.startsWith(fence)&&line.split(fence[0]).join('')===''){
        if(grammar)yield {rules:[...productions(lines)]}
        fence='';lines=[]
      }else if(grammar&&line.length<=8192)lines.push([n,line])
      continue
    }
    if(comment||line.startsWith('<!--')){comment=!line.includes('-->');continue}
    if(english){if(line===':::')english=false;continue}
    if(line===':::en'){english=true;continue}
    const mark=line.match(/^(`{3,}|~{3,})(.*)$/)
    if(mark){fence=mark[1];grammar=mark[2].trim()==='antlr4';continue}
    if(!line||line.length>4096)continue
    const title=line.match(/^#{1,6}\s+(.+?)(?::en\{.*)?$/)
    if(title)yield {title:title[1].replace(/[`*]/g,'').trim(),n}
    else yield {line,n}
  }
}

const condition=/(?:仅当|当且仅当|只有.{1,100}才|如果.{1,140}(?:则|那么|时|，)|当.{1,140}时|若.{1,100}则|前提是|必须满足)/
const consequence=/(?:必须|需要|不能|不允许|应当|不得|不可以|允许|报错|错误|异常|结果为|值为|求值|返回|合法|无效|有且仅有|抛出|才可以|类型为|类型是|不可变|为真|为假|为 true|为 false|可省略|可缺省|可选的|默认值)/
const exception=/(?:例外|特殊情况|除非|除了?.{1,80}(?:之外|以外)|但只有|但如果|但当|然而，|不过，)/
const item=/^(?:[-*+] |\d+[.、] )/
const listLead=/(?:如下|以下|下列|遵循|满足).{0,30}(?:规则|条件|情况|限制|约束|要求|规定|情形|语义|性质).{0,15}[:：]$/
const example=/(?:示例|举例|例如|比如|上例|下例|上述代码|下面的代码|上述示例|下列代码|上述程序)/
const hasName=(text,name)=>text.split(/[^A-Za-z_0-9]+/).includes(name)

export async function* discoverClauses(files){
  const books=new Map()
  for await(const file of files()){
    if(!appendix.test(file.path)||/(?:^|\/)(?:target|dist|node_modules|fixtures?)\//.test(file.path))continue
    const rules=new Map()
    for(const block of structure(file))for(const rule of block.rules??[]){
      rules.set(rule.name,rules.has(rule.name)?null:at(file,rule.start,rule.end))
    }
    if(rules.size)books.set(scope(file),rules)
  }
  if(!books.size)return
  for await(const file of files()){
    if(!chapter.test(file.path)||appendix.test(file.path))continue
    const book=books.get(scope(file))
    if(!book)continue
    let title='',rules=[],lead,prior
    for(const block of structure(file)){
      if(block.title){
        title=block.title;rules=[];lead=prior=undefined
        continue
      }
      if(block.rules){
        rules=block.rules;lead=prior=undefined
        continue
      }
      const {line,n}=block
      if(!title||!/[\u3400-\u9fff]/.test(line))continue
      if(example.test(line)||/\]\(|<a\s|^\|/.test(line)){lead=prior=undefined;continue}
      const clause=at(file,n)
      if(listLead.test(line)){
        lead=clause;prior=undefined
        continue
      }
      if(!item.test(line))lead=undefined
      const effect=consequence.test(line)
      const prerequisite=condition.test(line)
      const special=exception.test(line)
      if(lead&&(effect||prerequisite||special)){
        yield relation(lead,clause,special?'条款例外':prerequisite?'适用前提':'条款细化',
          '「'+title+'」的规则清单列出'+(special?'特殊情形':prerequisite?'适用条件':'具体约束'))
      }
      if(special&&prior&&!lead&&/^(?:但|然而|不过|例外|特殊情况|除非)/.test(line))
        yield relation(prior,clause,'条款例外','「'+title+'」的后续条款对前一项约束补充特殊情形')
      prior=effect&&!special?clause:undefined
      if(!effect||!rules.length)continue
      // A clause must name a local grammar symbol, or the *exact* section
      // subject attached to the primary production of this grammar block.
      const matches=rules.filter(r=>hasName(line,r.name))
      const subject=title.replace(/\s/g,'')
      const rule=matches.length===1?matches[0]:
        !matches.length&&subject.length>=3&&line.replace(/[`*\s]/g,'').includes(subject)?rules[0]:undefined
      if(!rule||!book.get(rule.name))continue
      const kind=special?'语法例外':prerequisite?'适用前提':'语义约束'
      const claim='「'+title+'」中 '+rule.name+' 的'+kind
      yield relation(at(file,rule.start,rule.end),clause,kind,claim)
      // Bind the appendix rule through the chapter-local declaration. This
      // records a correspondence, not equality of the two grammar bodies.
      yield relation(book.get(rule.name),clause,kind,'语法附录 '+rule.name+' 对应「'+title+'」中的'+kind)
    }
  }
}
