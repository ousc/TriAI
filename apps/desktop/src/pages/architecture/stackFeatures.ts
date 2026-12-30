// Presentation only. No relationship is derived from a directory name, a
// language extension or a README. Only material in this revision is eligible.
import type {AtlasSnapshot} from '../../api/atlasData'
import type {Snapshot} from './model'
import type {StackFeature,StackItem,StackSource} from './stackModel'

type Features=Map<string,StackFeature>
type Intro={roles:Map<string,Role>;summary?:string;summarySource?:StackSource;libraries?:StackFeature[]}
const languages=new Map<string,[string,RegExp]>([
  ['cj',['仓颉',/^\s*(?:macro\s+)?package\s+\w/]],
  ['c',['C',/^\s*#\s*(?:include|define)\s+/]],
  ...['cc','cpp','cxx'].map((v):[string,[string,RegExp]]=>[v,['C++',/^\s*(?:#\s*include\s*|namespace\s+\w)/]]),
  ...Object.entries({py:'Python',rs:'Rust',kt:'Kotlin',java:'Java',go:'Go',ts:'TypeScript',ets:'ArkTS',js:'JavaScript',
    swift:'Swift',proto:'Protocol Buffers',cs:'C#',ll:'LLVM IR'}).map(([ext,name]):[string,[string,RegExp]]=>
      [ext,[name,/^\s*(?:from|import|export|package|using|class|public|namespace|mod|use|pub|func|def|function|interface|syntax|message|define|declare)\s+/]])
])
function add(map:Features,kind:string,name:string,source:StackSource){
  const key=kind+'\0'+name
  const seen=map.get(key)
  if(!seen)map.set(key,{kind,name,sources:[source]})
  else if(seen.sources.length<6&&!seen.sources.some(s=>s.path===source.path&&s.line===source.line))seen.sources.push(source)
}
function plain(value:string){
  return value.replace(/\[([^\]]+)\]\([^)]+\)/g,'$1').replace(/[\x60*\u200b]/g,'').trim()
}
function firstSentence(s:string){
  return plain(s).split(/。|\.\s+/)[0].trim()
}
// Keep line numbers stable. Mask multiline comments and literal content,
// retaining only a real C linkage prefix. Skip statements after continuations.
function codeLines(lines:string[],ext:string){
  let close='',continued=false
  const py=ext==='py'
  return lines.map(raw=>{
    const hidden=!!close||continued
    continued=raw.endsWith('\\')
    for(let i=0;i<raw.length;){
      if(close){
        const end=raw.indexOf(close,i)
        if(end<0)break
        i=end+close.length;close='';continue
      }
      if(py?raw[i]==='#':raw.startsWith('//',i))break
      if(!py&&raw.startsWith('/*',i)){close='*/';i+=2;continue}
      if(raw[i]!=='R'&&raw[i]!=='"'&&raw[i]!=="'"&&raw[i]!=='\x60'){i++;continue}
      const literal=raw.slice(i,i+20)
      const rawString=literal.match(/^R"([^\s\\()]{0,16})\(/)
      if(rawString){close=')'+rawString[1]+'"';i+=rawString[0].length;continue}
      if(/^("{3}|'{3})/.test(literal)){close=literal.slice(0,3);i+=3;continue}
      if(raw[i]==='\x60'){close='\x60';i++;continue}
      const c=raw[i++]
      if(c==='"'||c==="'"){
        while(i<raw.length){
          const ch=raw[i++]
          if(ch===c)break
          if(ch==='\\')i++
        }
      }
    }
    return hidden?'':raw
  })
}
export type Role={text:string;source:StackSource}
// Only bind a section's introduction to the one root actually expanded in
// its tree. A repeated sibling without children is just orientation.
function sectionRoles(lines:string[],dirs:Set<string>,roles:Map<string,Role>,repo:string,commit:string,path:string){
  const sections=lines.flatMap((line,i)=>/^##\s+\S/.test(line)?[i]:[])
  const hints=new Map<string,Role[]>()
  for(const [index,start] of sections.entries()){
    const end=sections[index+1]??lines.length
    let section='',intro=-1,root='',fence=''
    const expanded=new Set<string>()
    for(let i=start+1;i<end;i++){
      const line=lines[i]
      const delimiter=line.match(/^\s*(\x60{3,}|~{3,})/)
      if(delimiter){fence=fence?'':delimiter[1];root='';continue}
      if(!fence){
        if(/^###\s+/.test(line)){section=line.replace(/^###\s+/,'').trim();continue}
        if(intro<0&&/^(?:简介|介绍|Introduction|Overview)$/i.test(section)&&/^[\p{L}]/u.test(line)&&line.length>12)intro=i
        continue
      }
      if(!/^(?:目录|目录结构|Directory(?: Structure)?|Layout)$/i.test(section))continue
      const tree=line.match(/^([│\s]*)(?:├|└)─+\s+([.\w-]+)/)
      if(!tree)continue
      if(!tree[1])root=tree[2]
      else if(root&&dirs.has(root+'/'+tree[2]))expanded.add(root)
    }
    if(expanded.size!==1||intro<0)continue
    const [dir]=expanded
    const list=hints.get(dir)??[]
    list.push({text:firstSentence(lines[intro]),source:{repo,commit,path,line:intro+1,text:lines[intro],label:'目录说明 · '+plain(lines[start].slice(3))}})
    hints.set(dir,list)
  }
  for(const [dir,list] of hints)if(list.length===1&&!roles.has(dir))roles.set(dir,list[0])
}
export function stackFeatures(snapshot:AtlasSnapshot|Snapshot,repo:string,items:Map<string,StackItem>,tools:Features,interfaces:Features):Intro{
  const pin=snapshot.repositories.find(r=>r.repo===repo)
  if(!pin||!('files' in pin)||!('texts' in snapshot)||!snapshot.texts)return {roles:new Map()}
  const {files,commit}=pin
  const texts=snapshot.texts as Record<string,string>
  const read=(path:string)=>texts[repo+'/'+commit+'/'+path]
  const dirs=new Set<string>(),roles=new Map<string,Role>(),counts=new Map<string,number>()
  for(const path of files){
    const detected=languages.get(path.slice(path.lastIndexOf('.')+1))
    if(detected&&read(path)&&!/(?:^|\/)(?:tests?|unittests?|examples?|samples?|third[_-]party|vendor|fixtures)\//i.test(path)){
      counts.set(detected[0],(counts.get(detected[0])??0)+1)
    }
    let n=path.indexOf('/')
    while(n>0){dirs.add(path.slice(0,n));n=path.indexOf('/',n+1)}
  }
  const intro:Intro={roles}
  const requirements:Features=new Map()
  let score=0
  const rootReadmes=files.filter(p=>/^readme(?:[._-]zh(?:[_-]cn)?)?\.md$/i.test(p)&&read(p))
  const readme=rootReadmes.find(p=>/zh/i.test(p))??rootReadmes[0]
  const saveRole=(path:string,description:string,source:StackSource)=>{
    if(dirs.has(path)&&roles.get(path)?.source.label!=='目录说明'&&description)roles.set(path,{text:firstSentence(description),source})
  }
  for(const path of files){
    const body=read(path)
    if(!body)continue
    const leaf=path.slice(path.lastIndexOf('/')+1)
    const ext=leaf.slice(leaf.lastIndexOf('.')+1)
    const isReadme=path===readme
    const examplePath=/(?:^|\/)(?:tests?|examples?|samples?|third[_-]party|vendor|fixtures)\//i.test(path)
    const guide=isReadme||/^docs?\/[^/]+\.md$/i.test(path)
    const lang=languages.get(ext)
    const manifest=['BUILD.gn','CMakeLists.txt','Cargo.toml','cjpm.toml','package.json'].includes(leaf)
    if(!guide&&!manifest&&!lang&&!/^(?:h|hpp)$/.test(ext))continue
    const source=(i:number,text:string,label:string):StackSource=>({repo,commit,path,line:i+1,text,label})
    const lines=guide||manifest?body.split('\n'):body.slice(0,32768).split('\n')
    if(isReadme)sectionRoles(lines,dirs,roles,repo,commit,path)
    const native=/^(?:cpp|cc|cxx|h|hpp|cj)$/.test(ext)
    if(!guide&&!manifest&&lang&&tools.has('源码语言\0'+lang[0])&&(!native||!/(?:extern\s+"C"|\bforeign\b)/.test(body)))continue
    const visible=guide||manifest?lines:codeLines(lines,ext)
    if(leaf==='package.json'&&!examplePath){
      try{
        const pkg=JSON.parse(body)
        const bin=typeof pkg.bin==='string'&&typeof pkg.name==='string'?{[pkg.name.split('/').pop()]:pkg.bin}:pkg.bin
        for(const [name,target] of Object.entries(bin??{})){
          if(typeof target!=='string'||!target||!name||target.includes('..')||!files.includes(path.slice(0,-leaf.length)+target.replace(/^\.\//,'')))continue
          const line=lines.findIndex(l=>l.includes(JSON.stringify(target))&&l.includes(JSON.stringify(typeof pkg.bin==='string'?'bin':name)))
          if(line>=0&&lines.findIndex(l=>l.includes('"bin"'))>=0)add(tools,'命令行入口',name,source(line,lines[line],'命令行入口'))
        }
      }catch{/* Incomplete manifests are not evidence for a shipped tool. */}
    }
    const parents:string[]=[]
    let matrix=false,api=false,fence='',shell=false,foundLanguage=false
    for(let i=0;i<lines.length;i++){
      const raw=lines[i],line=visible[i].trim()
      if(guide){
        if(isReadme){
          const tree=raw.match(/^([│\s]*)(?:├|└)─+\s+([.\w/-]+)(?:\s+#\s*(.*))?\s*$/)
          if(tree){
            const depth=Math.floor(tree[1].length/4)
            parents.splice(depth)
            if(depth===parents.length){
              parents.push(tree[2].replace(/\/$/,''))
              saveRole(parents.join('/'),tree[3]??'',source(i,raw,'目录说明'))
            }
          }
        }
        const delim=line.match(/^(\x60{3,}|~{3,})(\S*)/)
        if(delim){
          if(!fence){fence=delim[1];shell=/^(?:sh|bash|shell|console)$/i.test(delim[2])}
          else if(line.startsWith(fence)){fence='';shell=false}
          continue
        }
        if(fence){
          const cli=shell&&isReadme&&line.match(/^(?:\$\s+)?([a-zA-Z][\w.-]*)\s+(?:build|render|install|compile|generate|run)\b/)
          if(cli)add(tools,'文档示例命令',cli[1],source(i,raw,'命令示例'))
          continue
        }
        if(/^\|\s*(?:依赖构建工具|构建工具|build tools?)\s*\|/i.test(line))matrix=true
        if(!line.startsWith('|'))matrix=false
        if(matrix&&line.includes('✅')){
          const tool=line.match(/^\|\s*([\w.+-]+)\s*[:：]/)
          if(tool)add(requirements,'构建依赖',tool[1],source(i,raw,'构建依赖表'))
        }
        if(!isReadme)continue
        const required=line.match(/(?:需安装|依赖于|requires? )\s*\[([a-zA-Z][\w.+-]*)\]\([^)]+\)/i)
        if(required&&!/(?:不|无)需安装/.test(line))add(requirements,'构建依赖',required[1],source(i,raw,'安装要求'))
        const endpoint=line.match(/^[-*]\s+([\w-]+-API)[:：]\s*(?:提供|调用|用于)/i)
        if(endpoint)add(interfaces,'文档接口',endpoint[1],source(i,raw,'接入接口'))
        const link=line.match(/^[-*]\s+\[[^\]]+\]\((?:\.\/)?([\w./-]+)\/\)\s*[:：]\s*(.+)/)
        if(link)saveRole(link[1],link[2],source(i,raw,'目录说明'))
        if(/^(?:#{1,6}\s+)?(?:接口层|接口说明|interfaces?|interface layer)[:：]?$/i.test(line)){api=true;continue}
        if(line&&!/^[-*]\s/.test(line))api=false
        const entry=api&&line.match(/^[-*]\s+([^：:]{2,52})[:：]\s*(.+)$/)
        if(entry)add(interfaces,'文档接口',plain(entry[1]),source(i,raw,'接口说明'))
        const dep=line.match(/^>?\s*[-*]\s+\x60([^\x60]+)\x60\s*的使用主体是/)
        if(dep)add(requirements,'库依赖',dep[1],source(i,raw,'依赖说明'))
        const adapter=line.match(/^[-*]\s+\*\*([^*]+)\*\*.*通过(?:外部函数接口|FFI|RPC|IPC)/i)
        if(adapter)add(interfaces,'文档接口',adapter[1],source(i,raw,'接入方式'))
        if(i<32&&/^[\p{L}]/u.test(line)&&line.length>=12){
          const rank=/^本(?:仓|项目|工具|库|组件)(?:库)?(?:提供|实现|用于|包含|支持)/.test(line)?4:
            /(?:负责|定义|用于提供|旨在|provides|implements|defines)/i.test(line)?3:/[。.]$/.test(line)?1:0
          if(rank>score){
            const sentence=firstSentence(line).replace(/，(?:整体的?)?架构图如下.*$/,"")
            if(sentence.length>=10){score=rank;intro.summary=sentence;intro.summarySource=source(i,raw,'项目简介')}
          }
        }
        continue
      }
      if(!line||line.length>1200)continue
      if(manifest){
        const tool=leaf==='CMakeLists.txt'&&/^(?:cmake_minimum_required|project|add_(?:library|executable|subdirectory))\s*\(/i.test(line)?'CMake':
          leaf==='BUILD.gn'&&/^(?:import|group|action|executable|(?:ohos_)?(?:shared_library|static_library|source_set))\s*\(/.test(line)?'GN':
          /^\[package\]$/.test(line)&&leaf==='Cargo.toml'?'Cargo':
          /^\[(?:package|workspace)\]$/.test(line)&&leaf==='cjpm.toml'?'CJPM':
          leaf==='package.json'&&/^"packageManager"\s*:\s*"(npm|pnpm|yarn|bun)@/.exec(line)?.[1]
        if(tool){add(tools,'构建工具',tool,source(i,raw,'构建声明'));break}
        continue
      }
      if(lang&&!foundLanguage&&lang[1].test(line)){
        add(tools,'源码语言',lang[0],source(i,raw,'源码声明'));foundLanguage=true
      }
      if(examplePath)continue
      if(ext==='cj'&&/^(?:(?:public|private|internal|protected)\s+)?foreign\s+(?:\{|func\s+\w+\s*\()/.test(line)){
        add(interfaces,'外部函数声明','foreign',source(i,raw,'外部函数声明'))
      }
      if(/^(?:cpp|cc|cxx|h|hpp)$/.test(ext)&&/^extern\s+"C"\s*(?:\{|[\w\s*]+\s+\w+\s*\()/.test(line)){
        add(interfaces,'语言链接','extern "C"',source(i,raw,'C 语言链接声明'))
      }
    }
  }
  for(const item of items.values()){
    if(item.kind==='文档')continue
    const from=item.sources[0]?.path
    const dir=from?.includes('/')?from.slice(0,from.lastIndexOf('/')):''
    const key=item.kind==='目录'?item.name:dir
    const role=roles.get(key)
    if(!role||item.kind!=='目录'&&item.files.some(p=>!p.startsWith(key+'/')))continue
    item.role=item.kind==='目录'?role.text:'所在目录 · '+role.text
    item.sources.unshift(role.source)
  }
  // A README command and a manifest may describe the same tool. Retain
  // both locations while preferring the declaration as the primary source.
  for(const [key,tool] of tools){
    if(tool.kind!=='文档示例命令')continue
    const declared=[...tools.values()].find(x=>x.kind==='构建工具'&&x.name.toLowerCase()===tool.name.toLowerCase())
    if(declared){declared.sources.push(...tool.sources);tools.delete(key)}
  }
  // Count real paths only to order already witnessed languages.
  const order=(entry:StackFeature)=>entry.kind==='命令行入口'?0:entry.kind==='源码语言'?1:entry.kind==='构建工具'?2:3
  const ordered=[...tools].sort(([,a],[,b])=>order(a)-order(b)||
    (a.kind==='源码语言'?(counts.get(b.name)??0)-(counts.get(a.name)??0):0))
  tools.clear()
  for(const [key,value]of ordered)tools.set(key,value)
  return {...intro,libraries:[...requirements.values()]}
}
