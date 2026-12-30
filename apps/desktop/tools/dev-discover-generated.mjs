import {posix} from 'node:path'

// Evidence of source declarations only. No expansion of variables, execution
// of CMake or assumption about the include search order of a particular build.
const at=({repo,commit,path},start,end=start)=>({repo,commit,path,start,end})
const edge=(from,to,kind,claim)=>({from,to,kind,claim,status:'verified'})
const key=(f,path)=>[f.repo,f.commit,path].join('\0')
const cmake=/(?:^|\/)CMakeLists\.txt$|\.cmake$/i
const source=/\.(?:h|hpp|hh|hxx|inc|cpp|cc|cxx|c)$/i
const literal=s=>/^[\w.+-]+(?:\/[\w.+-]+)*$/.test(s)&&!s.split('/').some(p=>p==='.'||p==='..')
function unique(map,k,value){
  map.set(k,map.has(k)?null:value)
}

// Only literal adjacent commands at file scope. An intervening include,
// user macro, or flow-control statement can replace LLVM_TARGET_DEFINITIONS.
function* declarations(f){
  let input,depth=0,bracket,continuation=false,n=0
  for(const raw of f.text.split('\n')){
    n++
    const line=raw.trim()
    if(bracket){if(line.includes(bracket))bracket=undefined;continue}
    const open=line.match(/\[(=*)\[/)
    if(open){
      const close=']'+open[1]+']'
      if(!line.slice(open.index+open[0].length).includes(close))bracket=close
      input=undefined
      continue
    }
    if(continuation){if(/\)\s*(?:#.*)?$/.test(line))continuation=false;continue}
    if(!line||line.startsWith('#'))continue
    const command=line.match(/^([a-z_]\w*)\s*\(([^()]*)\)\s*(?:#.*)?$/i)
    if(!command){
      input=undefined
      if(/^[a-z_]\w*\s*\(/i.test(line)&&!line.includes(')'))continuation=true
      continue
    }
    const op=command[1].toLowerCase()
    if(/^(?:if|foreach|while|block|function|macro)$/.test(op))depth++
    if(/^end(?:if|foreach|while|block|function|macro)$/.test(op))depth--
    if(depth||op!=='tablegen'){
      input=undefined
      if(!depth&&op==='set'){
        const set=command[2].trim().match(/^LLVM_TARGET_DEFINITIONS\s+("?)(([\w.+/-]+)\.td)\1$/)
        if(set&&literal(set[2]))input={name:set[2],site:at(f,n)}
      }
      continue
    }
    const args=command[2].trim().split(/\s+/)
    const output=args[1]?.replace(/^"([^"]+)"$/,'$1')
    if(!output||!literal(output)||!source.test(output))continue
    const mode=args.find(s=>/^-gen-[\w-]+$/.test(s))
    const base=posix.dirname(f.path)
    // A separately included .cmake script need not live in its caller's
    // CMAKE_CURRENT_SOURCE_DIR. Only resolve relative paths in CMakeLists.
    if(posix.basename(f.path)!=='CMakeLists.txt')continue
    yield {site:at(f,n),output:posix.join(base,output),mode,
      input:input&&mode?{site:input.site,path:posix.join(base,input.name)}:undefined}
  }
}

// Blank comments and multiline strings without changing line numbers.
// Ordinary quoted include operands are read back from the original line.
function masked(text){
  return text.replace(/\/\/[^\n]*|\/\*[\s\S]*?(?:\*\/|$)|R"([\w]{0,16})\([\s\S]*?\)\1"|"(?:(?:\\[\s\S])|[^"\\\n])*"|'(?:\\.|[^'\\\n])+'/g,
    token=>token.replace(/[^\n]/g,' ').replace(/^ /,token.startsWith('/')?' ':'0'))
}

export async function* discoverGenerated(files){
  const rules=new Map(),inputs=new Set(),targets=new Set(),headers=new Map()
  for await(const f of files({accept:p=>cmake.test(p)})){
    if(!cmake.test(f.path)||!(/tablegen\s*\(/i.test(f.text)))continue
    for(const rule of declarations(f)){
      unique(rules,key(f,rule.output),rule)
      if(rule.input)inputs.add(rule.input.path)
      targets.add(rule.output)
    }
  }
  if(!inputs.size)return
  const anchors=new Map()
  for await(const f of files({accept:p=>inputs.has(p)||targets.has(p)})){
    if(targets.has(f.path))rules.delete(key(f,f.path)) // checked-in shadow
    if(!inputs.has(f.path))continue
    const index=masked(f.text).split('\n').findIndex(line=>/^\s*(?:def|class|include|multiclass|defm|let|defvar)\b/.test(line))
    if(index>=0)unique(anchors,key(f,f.path),at(f,index+1))
  }
  const seen=new Set(),names=new Set()
  for(const rule of rules.values()){
    if(!rule?.input)continue
    const {input,site,output,mode}=rule
    const td=anchors.get(key(site,input.path))
    if(!td)continue
    const id=key(site,site.path)+'\0'+input.site.start
    if(!seen.has(id)){
      seen.add(id)
      yield edge(td,input.site,'生成输入','LLVM_TARGET_DEFINITIONS 指定 '+input.path)
    }
    yield edge(input.site,site,'生成规则',input.path+' 配置 TableGen '+mode+' 输出 '+output)
    names.add(posix.basename(output))
    const rel=output.match(/(?:^|\/)include\/(.+)$/)?.[1]
    if(rel)unique(headers,key(site,rel),rule)
  }
  if(!seen.size)return
  // Avoid lexical scanning of large translation units with no relevant include.
  for await(const f of files({accept:p=>source.test(p)})){
    if(!source.test(f.path)||!f.text.includes('include'))continue
    let relevant=false
    for(const m of f.text.matchAll(/^[ \t]*#[ \t]*include[ \t]*[<"]([\w.+/-]+)[>"]/gm)){
      if(names.has(posix.basename(m[1]))){relevant=true;break}
    }
    if(!relevant)continue
    const lines=f.text.split('\n'),code=masked(f.text).split('\n')
    for(let i=0;i<code.length;i++){
      if(!/^\s*#\s*include\b/.test(code[i]))continue
      const match=lines[i].match(/^\s*#\s*include\s*(?:"([^"]+)"|<([^>]+)>)\s*(?:\/\/.*)?$/)
      if(!match)continue
      const path=match[1]||match[2]
      if(!literal(path))continue
      const local=match[1]?rules.get(key(f,posix.join(posix.dirname(f.path),path))):undefined
      const full=path.includes('/')?headers.get(key(f,path)):undefined
      if(local&&full&&local!==full)continue
      const rule=local||full
      if(!rule?.input||!anchors.get(key(f,rule.input.path)))continue
      yield edge(rule.site,at(f,i+1),'生成文件引用','TableGen 声明的输出路径与 #include '+path+' 对应')
    }
  }
}
