// Source evidence only. No build flags, linker map or execution trace is assumed.
import {posix} from 'node:path'
import {extractFFI} from './dev-ffi.mjs'

const header=/\.(?:h|hpp|hh|hxx|inc|ipp)$/i
const native=/\.(?:c|cc|cpp|cxx|m|mm|cu)$/i
const repoKey=(f,id)=>f.repo+'\0'+id
const copy=s=>Buffer.from(s).toString()
const at=({repo,commit,path},start)=>({repo,commit,path,start,end:start})
const edge=(from,to,kind,claim)=>({from,to,kind,claim,status:'candidate'})
// A conflicting pin or overloaded declaration must not become a first-hit link.
function unique(map,key,value){
  map.set(key,map.has(key)?null:value)
}
function linesOf(text){
  const starts=[0]
  for(let i=text.indexOf('\n');i>=0;i=text.indexOf('\n',i+1))starts.push(i+1)
  return offset=>{
    let lo=0,hi=starts.length
    while(lo<hi){
      const mid=(lo+hi)>>>1
      if(starts[mid]<=offset)lo=mid+1
      else hi=mid
    }
    return lo
  }
}
// Keep offsets and newlines. Only direct include and explicit ABI / package
// constructs below inspect literals, and their opening tokens must be live.
function mask(text){
  return text.replace(/\/\/[^\n]*|\/\*[\s\S]*?(?:\*\/|$)|R"([\w]{0,16})\([\s\S]*?\)\1"|"(?:(?:\\[\s\S])|[^"\\\n])*"|'(?:\\.|[^'\\\n])+'/g,
    m=>m.replace(/[^\n]/g,' ').replace(/^ /,m.startsWith('/')?' ':'0'))
}
function headerIndex(file,code,line,api){
  if(!code.includes('namespace'))return
  const scope=['']
  let last=0
  for(const token of code.matchAll(/[{};]/g)){
    const end=token.index,delim=token[0],parent=scope.at(-1)
    const start=last
    last=end+1
    if(delim==='}'){if(scope.length>1)scope.pop();continue}
    if(parent==null||end-start>4096){
      if(delim==='{')scope.push(null)
      continue
    }
    const head=code.slice(start,end).replace(/^[ \t]*#[^\n]*/gm,m=>' '.repeat(m.length))
    const ns=head.match(/\bnamespace\s+([A-Za-z_]\w*(?:::\w+)*)\s*$/)
    const type=head.match(/\b(?:class|struct|union|enum(?:\s+class)?)\s+(?:[A-Z_]+\s+)*([A-Za-z_]\w*)\s*(?:final\s*)?(?::[^{}]*)?$/)
    if(delim==='{'&&(ns||type)){
      const name=copy((ns||type)[1])
      if(type&&parent)unique(api,parent+name,{type:true,loc:at(file,line(start+type.index))})
      scope.push(parent+name+'::')
      continue
    }
    if(parent){
      const fn=head.match(/\b([A-Za-z_]\w*)\s*\(([^()]*)\)\s*(?:const\s*|noexcept\s*|override\s*|final\s*|=\s*0\s*)*$/)
      if(fn&&!/[=()]/.test(head.slice(0,fn.index))&&!/^(?:if|while|for|return|static_assert)$/.test(fn[1])){
        const args=fn[2].trim()
        const count=!args||args==='void'?0:args.split(',').length
        if(!/[<>]|\.\.\./.test(args)){
          const name=parent+copy(fn[1])
          const min=count-args.split('=').length+1
          const loc=at(file,line(start+fn.index))
          for(let i=Math.max(0,min);i<=count;i++)unique(api,name+'/'+i,{loc})
        }
      }
    }
    if(delim==='{')scope.push(null)
  }
}
function arity(code,open){
  let depth=0,count=0
  for(let i=open+1;i<code.length&&i<open+4096;i++){
    const c=code[i]
    if(c===')'&&!depth)return count+Number(!!code.slice(open+1,i).trim())
    if('([{'.includes(c))depth++
    if(')]}'.includes(c))depth--
    if(!depth&&c===',')count++
    if(!depth&&';<>'.includes(c)&&!(c==='>'&&code[i-1]==='-'))return
  }
}
function ffi(file){
  if(!/\.c$/.test(file.path)&&!/(?:\bextern\b|\bforeign\b|@C\b)/.test(file.text))return []
  return extractFFI(file.path,file.text.replace(/\b[A-Z][A-Z0-9_]*_EXPORT\b/g,' '))
}
export async function* discover(files){
  const definitions=new Map(),offsets=[]
  const headers=new Map(),api=new Map(),types=new Map(),abi=new Map(),externs=new Map(),intrinsics=new Map()
  for await(const f of files()){
    const {path,text}=f
    const h=header.test(path),cj=path.endsWith('.cj')
    if(!h&&!cj&&!native.test(path)&&!path.endsWith('.rs'))continue
    if(h||cj||text.includes('extern "C"')){
      const code=mask(text),line=linesOf(text)
      if(h){
        const first=code.search(/\S/)
        if(first>=0){
          const loc=at(f,line(first))
          unique(headers,path,loc)
          const suffix=path.match(/(?:^|\/)include\/(.+)$/)?.[1]
          if(suffix)unique(headers,suffix,loc)
        }
        headerIndex(f,code,line,api)
        for(const m of text.matchAll(/\b(?:const|constexpr)\s+(?:std::string|auto)\s+(\w+)\s*=\s*"(\w+)"\s*;/g)){
          if(code.startsWith('const',m.index))unique(definitions,repoKey(f,m[1]),{value:copy(m[2]),loc:at(f,line(m.index))})
        }
      }
      if(cj){
        const pkg=code.match(/^\s*(?:[\w]+\s+)?package\s+([\w.]+)/m)?.[1]
        if(pkg)for(const m of code.matchAll(/^[ \t]*@Intrinsic\s+(?:\w+\s+)*?func[ \t]+(\w+)\s*[<(]/gm)){
          const loc=at(f,line(m.index))
          loc.end=line(m.index+m[0].length-1)
          unique(intrinsics,copy(pkg.split('.').at(-1).toLowerCase()+'.'+m[1]),{loc,pkg:copy(pkg)})
        }
        if(pkg)for(const m of code.matchAll(/^[ \t]*public\s+(?:(?:open|abstract|sealed)\s+)*(class|struct|interface|enum|type)\s+(\w+)/gm)){
          unique(types,copy(pkg+'.'+m[2]),{loc:at(f,line(m.index)),decl:copy(m[1]),kind:m[1]==='interface'?'protocol':'type'})
        }
      }
      for(const m of text.matchAll(/\bextern\s+"C"\s+(?:[\w:*&]+\s+){1,6}(\w+)\s*\(/g)){
        if(code.startsWith('extern',m.index))unique(externs,copy(m[1]),at(f,line(m.index)))
      }
    }
    if(native.test(path)&&text.includes('offsetof')){
      const code=mask(text),line=linesOf(text)
      for(const m of code.matchAll(/static_assert\s*\(\s*offsetof\s*\(\s*(\w+)\s*,\s*(\w+)\s*\)\s*==\s*(0|sizeof\s*\(\s*void\s*\*\s*\)(?:\s*\*\s*\d+)?)\s*,/g)){
        const message=text.slice(m.index+m[0].length).match(/^\s*"([^"\n]{1,300})"/)
        if(!message||!/(?:sync|modify|offset|align)/i.test(message[1]))continue
        const loc=at(f,line(m.index))
        loc.end=line(m.index+m[0].length+message[0].length-1)
        offsets.push({loc,struct:copy(m[1]),field:copy(m[2]),message:copy(message[1]),words:m[3]==='0'?0:Number(m[3].match(/\d+$/)?.[0]??1)})
      }
    }
    for(const item of ffi(f))if(item.role==='export'){
      unique(abi,copy(item.symbol+item.signature),at(f,item.line))
    }
  }
  for await(const f of files()){
    const {path,text,repo}=f
    const cpp=native.test(path)||header.test(path)
    if(!cpp&&!/\.(?:cj|rs)$/.test(path))continue
    for(const item of ffi(f))if(item.role==='import'){
      const loc=abi.get(item.symbol+item.signature)
      if(loc&&loc.repo!==repo)yield edge(at(f,item.line),loc,'ffi',`C ABI · ${item.symbol} ${item.signature}`)
    }
    if(!cpp&&!path.endsWith('.cj'))continue
    const code=mask(text),line=linesOf(text)
    if(!cpp){
      for(const m of code.matchAll(/^[ \t]*import[ \t]+(\w+(?:\.\w+)+)(?=[ \t]*(?:as\s+\w+)?[ \t]*$)/gm)){
        const t=types.get(m[1])
        if(t&&t.loc.repo!==repo)yield edge(at(f,line(m.index+m[0].indexOf('import'))),t.loc,t.kind,'import '+m[1])
      }
      continue
    }
    if(code.includes('Offset')&&code.includes('constexpr')){
      const values=new Map()
      for(const m of code.matchAll(/constexpr\s+\w+\s+(\w+?)Offset(\w*)\s*=\s*(?:(\w+)\s*\+\s*)?(\d+)\s*;/g)){
        const prev=m[3]?values.get(m[3]):{value:0,start:m.index}
        if(!prev)continue
        const value=prev.value+Number(m[4])
        values.set(m[1]+'Offset'+m[2],{value,start:prev.start})
        const context=text.slice(Math.max(0,prev.start-240),prev.start)
        for(const {loc,struct,field,message,words} of offsets){
          if(loc.repo===repo||!message.toLowerCase().includes(repo.toLowerCase())||!context.includes(struct)||
             !/sync|offset|layout/i.test(context)||!m[1].toLowerCase().endsWith(field.toLowerCase())||words*8!==value)continue
          yield edge(loc,{...at(f,line(prev.start)),end:line(m.index)},'layout',struct+'.'+field+' · 64 位指针下偏移 '+value+' 字节，需核对目标 ABI')
        }
      }
    }
    // The compiler's per-package intrinsic registration table and a unique
    // @Intrinsic declaration jointly witness the contract, not a runtime call.
    if(code.includes('IntrinsicMap')){
      const constants=new Map()
      for(const m of text.matchAll(/\b(?:const|constexpr)\s+(?:std::string|auto)\s+(\w+)\s*=\s*"(\w+)"\s*;/g)){
        if(code.startsWith('const',m.index))unique(constants,m[1],m[2])
      }
      for(const map of code.matchAll(/\b(\w+)IntrinsicMap\s*=\s*\{([^;]*)\}\s*;/g)){
        const scope=map[1].toLowerCase()
        const base=map.index+map[0].indexOf('{')+1
        for(const pair of map[2].matchAll(/\{\s*(\w+)\s*,\s*(\w+)\s*\}/g)){
          const decl=definitions.get(repoKey(f,pair[1]))
          const included=decl&&[...text.matchAll(/^\s*#\s*include\s*[<"]([^>"]+)[>"]/gm)].some(i=>decl.loc.path.endsWith('/'+i[1])||decl.loc.path===i[1])
          const symbol=constants.get(pair[1])??(included?decl.value:null)
          if(!symbol)continue
          const target=intrinsics.get(scope+'.'+symbol)
          if(target&&target.loc.repo!==repo){
            yield edge(at(f,line(base+pair.index)),target.loc,'protocol',pair[2]+' · @Intrinsic '+target.pkg+'.'+symbol+(included?' · '+decl.loc.path+':'+decl.loc.start:''))
          }
        }
      }
    }
    if(!code.includes('#')&&!text.includes('"'))continue
    const direct=new Set()
    for(const m of text.matchAll(/^[ \t]*#[ \t]*include[ \t]*(?:"([^"\n]+)"|<([^>\n]+)>)/gm)){
      if(code[m.index+m[0].indexOf('#')]!=='#')continue
      const name=m[1]||m[2]
      if(!name.includes('/'))continue
      if(m[1]&&headers.has(posix.join(posix.dirname(path),name)))continue
      const loc=headers.get(name)
      if(!loc||loc.repo===repo)continue
      direct.add(loc.repo+'\0'+loc.path)
      yield edge(at(f,line(m.index)),loc,'include','#include '+name)
    }
    if(direct.size)for(const m of code.matchAll(/\b\w+(?:::\w+)+\b/g)){
      const open=m.index+m[0].length
      const paren=code.slice(open,open+64).match(/^\s*\(/)
      const key=paren?m[0]+'/'+arity(code,open+paren[0].length-1):m[0]
      const target=api.get(key)
      if(!target||!direct.has(target.loc.repo+'\0'+target.loc.path))continue
      yield edge(at(f,line(m.index)),target.loc,target.type?'type':'call',m[0]+(target.type?'':'()'))
    }
    for(const m of text.matchAll(/\b(?:CallIntrinsicFunction|getOrInsertFunction|GetOrCreateFunction|dlsym)\s*\(\s*(?:[^,;"\n]{1,240},\s*)?"(\w+)"/g)){
      if(code[m.index]!==m[0][0])continue
      const loc=externs.get(m[1])
      if(loc&&loc.repo!==repo)yield edge(at(f,line(m.index)),loc,'ffi','extern "C" · '+m[1])
    }
    for(const m of text.matchAll(/\b(?:Get|Find|Lookup)(Struct|Class|Interface|Enum|Record|Protocol)?(?:Type|Def|Decl)\s*\(\s*"([\w.]+)"\s*,\s*"(\w+)"\s*[,)]/g)){
      if(code[m.index]!==m[0][0])continue
      const name=m[2]+'.'+m[3],t=types.get(name)
      if(t&&t.loc.repo!==repo&&(!m[1]||m[1]==='Record'||m[1]==='Protocol'&&t.kind==='protocol'||m[1].toLowerCase()===t.decl)){
        yield edge(at(f,line(m.index)),t.loc,t.kind,name)
      }
    }
    for(const m of text.matchAll(/\b(?:MDString::get|GetTypeByName|GetQualifiedName)\s*\(\s*(?:[^,;"\n]{1,240},\s*)?"([\w.]+):(\w+)"/g)){
      if(code[m.index]!==m[0][0])continue
      const name=m[1]+'.'+m[2],t=types.get(name)
      if(t&&t.loc.repo!==repo)yield edge(at(f,line(m.index)),t.loc,t.kind,name)
    }
    for(const m of text.matchAll(/\b(\w+)(?:->|\.)GetPackageName\(\)\s*==\s*"([\w.]+)"\s*&&\s*\1(?:->|\.)Get(?:SrcCodeIdentifier|Name)\(\)\s*==\s*"(\w+)"/g)){
      if(code[m.index]!==m[0][0])continue
      const name=m[2]+'.'+m[3],t=types.get(name)
      if(t&&t.loc.repo!==repo)yield edge(at(f,line(m.index)),t.loc,t.kind,name)
    }
  }
}
