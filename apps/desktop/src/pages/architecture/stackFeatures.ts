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
export function codeLines(lines:string[],ext:string){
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
type Cite=(i:number,text:string,label:string)=>StackSource
const ancillary=/(?:^|\/)(?:docs?|test[_-]?suites?|tests?|(?:unit|fuzz|system|integration|module|benchmark|performance)_?tests?|examples?|samples?|demos?|mocks?|benchmarks?|third[_-]party|vendor|fixtures?|testdata)(?:\/|$)|(?:^|[\/_.-])(?:tests?|samples?|examples?|mocks?|fuzztests?|unittests?|demos?|benchmarks?)(?:[_.-]|$)/i

function excluded(path:string){
  return ancillary.test(path)||/(?:^|\/)I?Mock[A-Z][^/]*$/.test(path)
}

// Keep self-identification separate from downstream consumers, feature
// lists and a directory merely called "frameworks".
function frameworkName(line:string){
  const text=plain(line)
  const subject=text.match(/^([A-Za-z][\w.+-]{1,48})(?:（[^）]+）)?(?:开发)?框架(?:组件)?(?:是|提供|支持|负责)/)
    ??text.match(/^([A-Za-z][\w.+-]{1,48})(?:（[^）]+）)?(?:组件|项目)?是(?:一套|一个|一种)?[^，。；]{2,90}框架[。；，]/)
    ??text.match(/^(?:The )?([A-Z][\w.+-]*(?: [A-Z][\w.+-]*){0,3}) [Ff]ramework (?:provides|supports|implements)\b/)
  return subject?.[1]
}

// Use the component's own published kit list. A dependency, test target or
// mention of the same GN label outside inner_kits cannot witness an export.
function componentKits(body:string,lines:string[],cite:Cite,interfaces:Features){
  let kits:unknown
  try{kits=JSON.parse(body)?.component?.build?.inner_kits}catch{return}
  if(!Array.isArray(kits))return
  const starts=lines.flatMap((raw,i)=>/"inner_kits"\s*:/.test(raw)?[i]:[])
  if(starts.length!==1)return
  const names=new Set<string>()
  for(const kit of kits){
    const name=kit?.name
    if(typeof name==='string'&&/^\/\/[\w./-]+:[\w.+-]+$/.test(name)&&!ancillary.test(name.replace(/^\/\/(?:third[_-]party|vendor)\//i,'').replace(':','/')))names.add(name)
  }
  let depth=0,opened=false
  for(let i=starts[0];i<lines.length;i++){
    const text=i===starts[0]?lines[i].slice(lines[i].indexOf('"inner_kits"')):lines[i]
    for(const match of text.matchAll(/"name"\s*:\s*"([^"\\]+)"|"(?:[^"\\]|\\.)*"|[\[\]{}]/g)){
      const token=match[0],name=match[1]
      if(!opened){if(token==='['){opened=true;depth=1}continue}
      if(token==='['||token==='{')depth++
      else if(token===']'||token==='}'){if(--depth===0)return}
      else if(depth===2&&names.has(name))add(interfaces,'组件接口',name.split(':')[1],cite(i,lines[i],'组件导出清单'))
    }
  }
}

// Require an actual install rule for CMake. For GN a binary must be
// explicitly installable, with tests and prebuilt tools kept out.
function commandTargets(lines:string[],gn:boolean,cite:Cite,interfaces:Features){
  const commands=new Map<string,{line:number;variable:number}>(),installed=new Map<string,number>()
  const bindings=new Map<string,{name:string;line:number}>(),generated=new Map<string,number>()
  const resolve=(token:string)=>token.startsWith('${')?bindings.get(token.slice(2,-1)):
    /^[\w.+-]+$/.test(token)?{name:token,line:-1}:undefined
  let close=''
  for(let i=0;i<lines.length;i++){
    const raw=lines[i]
    if(close){if(raw.includes(close))close='';continue}
    const block=!gn&&raw.match(/\[(=*)\[/)
    if(block&&!raw.includes(']'+block[1]+']')){close=']'+block[1]+']';continue}
    if(gn){
      const m=raw.match(/^\s*(?:ohos_)?executable\s*\(\s*"([\w.+-]+)"\s*\)\s*\{/)
      if(!m||ancillary.test(m[1]))continue
      let depth=0,install=-1,test=false
      for(let j=i;j<lines.length;j++){
        const row=lines[j].replace(/"(?:[^"\\]|\\.)*"|#.*/g,'')
        if(/^\s*testonly\s*=/.test(row))test=true
        if(/^\s*install_enable\s*=/.test(row)){
          if(depth!==1||install>=0||!/^\s*install_enable\s*=\s*true\s*$/.test(row))test=true
          else install=j
        }
        for(const ch of row)if(ch==='{')depth++;else if(ch==='}')depth--
        if(depth<=0){
          if(depth===0&&install>=0&&!test){
            add(interfaces,'可执行目标',m[1],cite(i,raw,'可执行目标声明'))
            add(interfaces,'可执行目标',m[1],cite(install,lines[install],'安装声明'))
          }
          break
        }
      }
      continue
    }
    const assign=raw.match(/^\s*set\s*\(\s*([A-Za-z_]\w*)\s+"?([\w.+-]+)"?\s*\)\s*(?:#.*)?$/i)
    if(assign){
      bindings.set(assign[1],{name:assign[2],line:i})
      continue
    }
    const mutation=raw.match(/^\s*(?:set|unset|option)\s*\(\s*([A-Za-z_]\w*)\b/i)
    if(mutation){bindings.delete(mutation[1]);continue}
    if(!/^\s*(?:add_executable|install|configure_file)\s*\(/i.test(raw))continue
    let call=raw.replace(/#.*/,'')
    for(let j=i+1;j<Math.min(i+32,lines.length)&&!call.includes(')');j++)call+=' '+lines[j].replace(/#.*/,'')
    // Pair a generated pkg-config file with its exact installed path.
    const output=call.match(/^\s*configure_file\s*\(\s*\S+\s+"?([^"\s)]+\.pc)"?(?=\s|\))/i)?.[1]
    if(output)generated.set(output,i)
    const file=call.match(/^\s*install\s*\(\s*FILES\s+"?([^"\s)]+\.pc)"?\s+DESTINATION\s+"?(?:[^"\s)]+\/)?pkgconfig\b[^)]*\)/i)?.[1]
    if(file&&generated.has(file)){
      const pkg=file.split('/').pop()?.match(/^([\w.+-]+)\.pc$/)?.[1]
      if(pkg&&!ancillary.test(pkg)){
        const start=generated.get(file)!
        add(interfaces,'pkg-config 接口',pkg,cite(i,raw,'安装 pkg-config 声明'))
        add(interfaces,'pkg-config 接口',pkg,cite(start,lines[start],'生成 pkg-config 声明'))
      }
    }
    const decl=call.match(/^\s*add_executable\s*\(\s*"?([\w.+-]+|\$\{\w+\})"?\s+([^)]*)\)/i)
    if(decl&&!/\b(?:ALIAS|IMPORTED|EXCLUDE_FROM_ALL)\b/i.test(decl[2])){
      const binding=resolve(decl[1])
      if(binding&&!ancillary.test(binding.name))commands.set(binding.name,{line:i,variable:binding.line})
    }
    const install=call.match(/^\s*install\s*\(\s*TARGETS\s+([^)]*)\)/i)
    if(install)for(const token of install[1].trim().split(/\s+/)){
      if(/^(?:ARCHIVE|LIBRARY|RUNTIME|DESTINATION|EXPORT|COMPONENT|PERMISSIONS|CONFIGURATIONS|INCLUDES|BUNDLE|FRAMEWORK|OPTIONAL|OBJECTS|PUBLIC_HEADER|PRIVATE_HEADER|RESOURCE)$/i.test(token))break
      const binding=resolve(token.replace(/^"|"$/g,''))
      if(binding)installed.set(binding.name,i)
    }
  }
  for(const [name,{line,variable}] of commands){
    const install=installed.get(name)
    if(install===undefined||install<line)continue
    add(interfaces,'可执行目标',name,cite(line,lines[line],'可执行目标声明'))
    if(variable>=0)add(interfaces,'可执行目标',name,cite(variable,lines[variable],'目标名称'))
    add(interfaces,'可执行目标',name,cite(install,lines[install],'安装声明'))
  }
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
  // Incoming imports may also resolve to test-only packages in the index.
  // Filter their view copies only; the source graph stays intact.
  for(const [key,feature] of interfaces){
    // Paired importer/declaration witnesses cannot be shown as a single endpoint.
    if(feature.sources.some(s=>excluded(s.path)))interfaces.delete(key)
  }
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
    const examplePath=excluded(path)
    const guide=isReadme||/^docs?\/[^/]+\.md$/i.test(path)
    const lang=languages.get(ext)
    const manifest=['BUILD.gn','CMakeLists.txt','Cargo.toml','cjpm.toml','package.json'].includes(leaf)
    if(!guide&&examplePath)continue
    if(!guide&&!manifest&&!lang&&!/^(?:h|hpp|idl|aidl)$/.test(ext)&&leaf!=='bundle.json')continue
    const source=(i:number,text:string,label:string):StackSource=>({repo,commit,path,line:i+1,text,label})
    if(leaf==='bundle.json'){componentKits(body,body.split('\n'),source,interfaces);continue}
    const named=/\.d\.(?:ts|ets)$/.test(path)||/^(?:idl|aidl|proto)$/.test(ext)
    const native=/^(?:c|cpp|cc|cxx|h|hpp|cj)$/.test(ext)
    const exported=native&&/_(?:EXPORT|EXTERN|API)\b/.test(body)
    const protocol=/^(?:cj|java|kt|swift|cs|rs)$/.test(ext)&&/^(?:public\s+(?:interface|protocol)|pub\s+trait)\s+/m.test(body)
    if(!guide&&!manifest&&!named&&!protocol&&lang&&tools.has('源码语言\0'+lang[0])
        &&(!native||!exported&&!/(?:extern\s+"C"|\bforeign\b)/.test(body)))continue
    // A cheap whole-file probe selects files needing declaration scans.
    // Process from the start to preserve block comment and literal state.
    const lines=(guide||manifest||named||exported||protocol?body:body.slice(0,32768)).split('\n')
    if(leaf==='BUILD.gn'||leaf==='CMakeLists.txt')commandTargets(lines,leaf==='BUILD.gn',source,interfaces)
    if(isReadme)sectionRoles(lines,dirs,roles,repo,commit,path)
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
        const framework=i<40&&frameworkName(line)
        if(framework)add(tools,'框架',framework,source(i,raw,'框架说明'))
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
      if(protocol){
        const api=visible[i].match(/^(?:public\s+(?:interface|protocol)|pub\s+trait)\s+([A-Za-z_]\w*)\b/)
        if(api)add(interfaces,'公开接口声明',api[1],source(i,raw,'公开接口声明'))
      }
      if(named){
        const iface=ext==='proto'?line.match(/^service\s+(\w+)\s*\{/):
          /^(?:aidl|idl)$/.test(ext)?line.match(/^(?:oneway\s+)?interface\s+([\w.]+)\s*(?:extends\s+[\w.]+\s*)?(?:\{|$)/):
          line.match(/^(?:export\s+)?declare\s+module\s+["']([^"']+)["']\s*\{/)
        if(iface)add(interfaces,ext==='proto'?'RPC 服务':ext.endsWith('idl')?'接口声明':'模块声明',iface[1],source(i,raw,'接口声明'))
      }
      if(native&&ext!=='cj'){
        const api=line.match(/^(?:class|struct)\s+[A-Z][A-Z0-9_]*_(?:EXPORT|API)\s+([A-Za-z_]\w*)\s*(?:final\s*)?(?:[:{]|$)/)
          ??line.match(/^(?:extern\s+"C"\s+)?[A-Z][A-Z0-9_]*_(?:EXPORT|EXTERN|API)\s+(?:[\w:*&]+\s+)+[*&]?([A-Za-z_]\w*)\s*\(/)
        if(api)add(interfaces,'导出声明',api[1],source(i,raw,'源码导出标记'))
      }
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
  // Keep component and executable entry points visible above individual
  // declarations, without discarding the latter from the expanded list.
  const priority=(f:StackFeature)=>f.kind==='pkg-config 接口'?0:f.kind==='可执行目标'?1:
    f.kind==='组件接口'?2:f.kind==='语言链接'||f.kind==='外部函数声明'?4:3
  const entries=[...interfaces].sort(([,a],[,b])=>priority(a)-priority(b))
  interfaces.clear()
  for(const [key,item] of entries)interfaces.set(key,item)
  return {...intro,libraries:[...requirements.values()]}
}
