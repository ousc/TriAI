// A chapter title alone is not a definition. Require a positive, scoped
// definition witness AND an explicit grammatical role in a separate sentence.
// This verifies a textual dependency, never the truth of a derived assertion.
function describes(sentence,title){
 const value=sentence.trim().replace(/^(?:[-+]|\d+[.)])\s*/,'')
 if(!title||title.length<3||title.length>60||/[，。？！：]/.test(title))return false
 const at=value.indexOf(title)
 if(at<0)return false
 const left=value.slice(0,at).trim(),right=value.slice(at+title.length).trim()
 if(/(?:被?称为|叫作|定义为|称作|来定义)$/.test(left)&&(!right||/^[（(，,]/.test(right)))return true
 if(left&&!/^(?:一个|所谓|在.{1,18}中[，,]?)$/.test(left))return false
 const tail=right.replace(/^[（(][^()（）]{1,60}[）)]\s*/,'')
 return /^(?:是指|指的是|是一[个种类]|由.{1,80}(?:组成|构成|定义)|用于|表示|包括|分为|是其|用.{1,30}修饰|通过.{1,60}来声明|的第一个隐式参数是)/.test(tail)
}
const plain=s=>s.replace(/[`*]/g,'').replace(/\s+/g,' ').trim()
const clean=s=>plain(s.replace(/\[[^\]]*\]\([^)]+\)/g,' '))
function endpoint(e){
 return e&&typeof e.path==='string'&&/\.md$/i.test(e.path)&&Number.isSafeInteger(e.start)&&e.start>0&&e.start===e.end
}

// Retain physical line offsets, ignoring HTML comments and fenced examples.
function parse(text){
 const lines=text.split(/\r?\n/),titles=new Map(),counts=new Map(),sections=[]
 let fence='',comment=false,scope=0
 for(let i=0;i<lines.length;i++){
  const s=lines[i].trim()
  if(comment||s.includes('<!--')){
   comment=(comment||s.includes('<!--'))&&!s.includes('-->')
   lines[i]='';continue
  }
  if(fence){
   if(s.startsWith(fence)&&!s.slice(fence.length).trim())fence=''
   lines[i]='';continue
  }
  const marker=s.match(/^(`{3,}|~{3,})/)
  if(marker){fence=marker[1];lines[i]='';continue}
  const h=s.match(/^(#{1,6})\s+(.+?)(?::en\{([^{}]+)\}:)?$/)
  if(h){
   const zh=plain(h[2]),en=plain(h[3]??'')
   scope=i+1
   titles.set(scope,{zh,en,level:h[1].length})
   counts.set(zh,(counts.get(zh)??0)+1)
  }
  sections[i]=scope
 }
 return {lines,titles,counts,sections}
}

function definition(doc,line){
 const h=doc.titles.get(line)
 if(!h||doc.counts.get(h.zh)!==1)return
 for(let i=line;i<Math.min(doc.lines.length,line+32);i++){
  const child=doc.titles.get(i+1)
  if(child&&(child.level<=h.level||!child.zh.startsWith(h.zh+'的')))break
  const text=clean(doc.lines[i])
  if(!text||/^(?:>|\/\/|\||::|#)/.test(text))continue
  for(const sentence of text.split(/[。！？]/)){
   if(describes(sentence,h.zh)&&!/(?:并非|并不|不再|不是|不可|禁止|否定|错误|反例|不能)/.test(sentence))
    return {...h,line:i+1}
  }
 }
}

// Connect only predicates governing the term itself; a modal in an unrelated
// clause, a list of keywords, or an illustrative identifier is insufficient.
function role(left,right,term){
 const l=left.trimEnd(),r=right.trimStart()
 if(/(?:并非|不是|不得不|不能不|不一定|不需要|无需|无法确定|错误示例|反例|not necessarily|not true that)/i.test(left+term+right))return
 if(/(?:不得|禁止|不能|不允许|不支持|必须|应当|需要|要求|只能)(?:使用|包含|定义|声明|指定|调用|传入|重载|修改|具有|提供|作为|是|有)?(?:一个|任何|其他|该)?$/.test(l)||
    /^(?:的(?:声明|定义|类型|参数|调用|初始化|访问))?(?:中|后|前|之间|时)?(?:必须|要求|不允许|不支持|禁止|不得|只能|不能|应当|需要)/.test(r)||
    /\b(?:must|shall|may not|cannot|can not|do not|does not|must not|shall not|should not) (?:have|contain|use|accept|call|support|define|specify|be|include|declare)(?: an?| any)?$/i.test(l)||
    /^(?:must|cannot|shall|may not|are prohibited|are required|are not allowed)\b/i.test(r))
   return '条款约束'
 if(/(?:除|除了|除去)$/.test(l)&&/^(?:以外|之外|外)/.test(r)||
    /\b(?:except for|except|other than)(?: an?| the)?$/i.test(l))return '例外条件'
 if(/(?:则|就是|为|是|取|得到|推导为|确定为|返回)(?:其|两者的|各分支的|一个)?$/.test(l)&&
    /(?:表达式的类型|类型推导|返回类型|结果类型|函数类型)/.test(l)&&
    !/(?:不是|不为|并非|是否|如果|假设|若)/.test(l))return '类型推导'
 if(/^(?:若|当|如果|对于|针对|在)(?:一个|该|所有|每个|每一个)?$/.test(l)&&
    /^(?:中|时|的|有|是|为|具备|具有|存在|包含|被|上|内|$)/.test(r)||
    /^(?:if|when|for|in|within) (?:an? |the |any |each )?$/i.test(left))return '适用范围'
 if(/(?:是一种|是一个|称为|作为|使用|调用|执行|允许|支持|包含|声明|定义|返回|属于|通过|需要|具有|访问|修饰)(?:一种|一个|特殊的|相应的|该|某个)?$/.test(l)||
    /^(?:的(?:类型|语法|定义|声明|作用域|类型形参|参数|调用|返回类型|修饰符|值|实例|初始化|构造器|访问级别)|用于|表示|是一种|可以|支持)/.test(r)||
    /\b(?:is|are|uses?|calls?|contains?|includes?|accepts?|supports?|as|can have)(?: an?| the)?$/i.test(l))
   return '定义使用'
}

function find(doc,use,target,def,swapped){
 const heading=definition(target,def.start)
 const source=doc.lines[use.start-1]
 if(!heading||!source||source.length>4096||doc.titles.has(use.start)||
   !doc.sections[use.start-1]||/^\s*(?:\||::|>|\/\/)/.test(source))return
 if(doc===target&&doc.sections[use.start-1]===def.start)return
 if(/(?:反例|错误示例|错误用法|以下(?:代码|写法)不合法|counter[- ]?example|invalid example|not necessarily)/i.test(source))return
 const text=clean(source).replace(/^(?:[-+]|\d+[.)])\s+/,'')
 for(const sentence of text.split(/[。！？;；]|\.\s+/)){
  for(const title of [heading.zh,heading.en]){
   if(!title)continue
   const term=title.toLowerCase(),lower=sentence.toLowerCase()
   for(let i=lower.indexOf(term);i>=0;i=lower.indexOf(term,i+term.length)){
    const before=sentence.slice(0,i),after=sentence.slice(i+term.length)
    if(/^[a-z]/.test(term)&&/[a-z0-9_]$/i.test(before)||/[a-z]$/.test(term)&&/^[a-z0-9_]/i.test(after))continue
    if(/(?:非|反|伪|non-)$/.test(before)||/^(?:声明|表达式|类型|函数|实例|操作符|字面量|转换|形参|参数|约定|检查)/.test(after))continue
    const left=before.split(/[,，:：]/).at(-1),right=after.split(/[,，:：]/)[0]
    const kind=role(left,right,title)
    if(!kind)continue
    const quote=sentence.trim()
    if(!quote||quote.length>240)continue
    const reverse=kind==='定义使用'?!swapped:swapped
    return {kind,definitionLine:heading.line,definitionSide:swapped?'from':'to',claim:'「'+heading.zh+'」的界定见章节第 '+heading.line+' 行。'+kind+'依据为「'+quote+'」。',...(reverse?{reverse}: {})}
   }
  }
 }
}

export async function verifyClauses(row,read){
 const {from,to,kind}=row
 if(!['术语关联','条款关联'].includes(kind)||!endpoint(from)||!endpoint(to)||
    !from.repo||from.repo!==to.repo||!from.commit||from.commit!==to.commit)return
 const a=await read(from),b=from.path===to.path?a:await read(to)
 if(typeof a!=='string'||typeof b!=='string')return
 const x=parse(a),y=from.path===to.path?x:parse(b)
 if(from.excerpt!==undefined&&x.lines[from.start-1]!==from.excerpt||
    to.excerpt!==undefined&&y.lines[to.start-1]!==to.excerpt)return
 return find(x,from,y,to,false)??find(y,to,x,from,true)
}

// A named grammar production and a normative statement in its own section.
// Appendix-to-chapter edges require an independent binding and stay candidates.
export async function verifyGrammar({from,to,kind},read){
 if(!['语义约束','语法例外','适用前提'].includes(kind)||from.repo!==to.repo||
    from.commit!==to.commit||from.path!==to.path||from.end>=to.start)return
 const name=from.excerpt.match(/^\s*([A-Za-z_]\w*)\s*:[\s\S]+;\s*$/)?.[1]
 if(!name||!to.excerpt.includes('`'+name+'`'))return
 const between=(await read(from)).split('\n').slice(from.end,to.start-1)
 if(between.some(l=>/^\s*#/.test(l)))return
 const sentence=to.excerpt.split(/[。；]/).find(s=>s.includes('`'+name+'`')&&
   /不得|必须|不能|不允许|只能|除外|例外|如果.+则|若.+则/.test(s)&&!/(例如|示例|反例|注意事项)/.test(s))
 if(sentence&&sentence.length<250)return {kind,claim:'产生式 '+name+' 的条款明确规定「'+sentence.trim()+'」'}
}
