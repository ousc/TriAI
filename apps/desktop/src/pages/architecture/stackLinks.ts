import type {StackHierarchy,StackSource} from './stackModel'

export type ConditionalLink={source:string;target:string;name:string;sources:StackSource[]}
type Site={root:string;refs:StackSource[];name:string;search?:StackSource[]}
type Frame={guards:StackSource[];alternate:boolean}
type Binding={value:string;at:StackSource;guards:StackSource[];unless:StackSource[]}

// Top-level, single-line, literal CMake declarations only. This is a possible
// library provider, not CMake target identity or a linker's resolution.
export function conditionalLinks(repo:string,commit:string,texts:Record<string,string>|undefined,tree:StackHierarchy):ConditionalLink[]{
  if(!texts||tree.roots.length<2)return []
  const providers=new Map<string,Site[]>(),uses:Site[]=[]
  for(const root of tree.roots){
    const node=tree.nodes.get(root)!
    for(const path of node.files){
      if(!/(?:^|\/)CMakeLists\.txt$/.test(path)||tree.shared.has(path))continue
      const body=texts[[repo,commit,path].join('/')]
      if(!body||/#?\[=*\[/.test(body))continue
      const scope:Frame[]=[],bindings=new Map<string,Binding>(),declared=new Map<string,StackSource[]>()
      const guards=()=>scope.flatMap(f=>f.guards)
      const active=(refs:StackSource[])=>refs.every(g=>guards().includes(g))
      const dirs=new Map<string,StackSource[]>()
      const local:Site[]=[],targets:Site[]=[]
      let skip=0,macro=0,bad=false
      for(const [index,text] of body.split(/\r?\n/).entries()){
        const code=text.trim()
        if(!code||code.startsWith('#'))continue
        const at=(label:string):StackSource=>({repo,commit,path,line:index+1,text,label})
        // Do not interpret command-looking lines within another command.
        const bare=code.replace(/"(?:[^"\\]|\\.)*"/g,'').split('#')[0]
        const nested=skip>0
        skip+=(bare.match(/\(/g)?.length??0)-(bare.match(/\)/g)?.length??0)
        if(skip<0){bad=true;break}
        if(nested)continue
        const m=/^(\w+)\s*\((.*)$/.exec(code)
        if(!m)continue
        const op=m[1].toLowerCase()
        if(/^(function|macro|foreach|while|block)$/.test(op)){macro++;continue}
        if(/^(endfunction|endmacro|endforeach|endwhile|endblock)$/.test(op)){macro--;continue}
        if(macro)continue
        if(op==='if'){scope.push({guards:[at('条件')],alternate:false});continue}
        if(op==='else'||op==='elseif'){
          const top=scope.at(-1)
          if(!top){bad=true;break}
          top.alternate=true
          top.guards.push(at('其他条件'))
          continue
        }
        if(op==='endif'){
          if(!scope.pop()){bad=true;break}
          continue
        }
        if(!/^(set|unset|add_library|add_executable|target_link_libraries|target_link_directories)$/.test(op))continue
        const argv=m[2].split(/[)#]/)[0].trim().split(/\s+/).map(x=>x.replace(/^"([^"]*)"$/,'$1'))
        const [key,value]=argv
        const literal=(k:string)=>/^[\w.+-]+$/.test(k)
        if(op==='set'||op==='unset'){
          const prev=bindings.get(key)
          if(prev&&active(prev.guards)&&prev.guards.length<guards().length&&!scope.at(-1)?.alternate){
            prev.unless.push(...guards().slice(prev.guards.length),at('条件分支改写链接参数'))
          }else if(op==='set'&&!skip&&argv.length===2&&literal(value)){
            bindings.set(key,{value,at:at('变量赋值'),guards:guards(),unless:[]})
          }else bindings.delete(key)
          continue
        }
        function resolve(k:string){
          if(literal(k))return {name:k,refs:[]}
          const name=/^\$\{(\w+)\}$/.exec(k)?.[1]
          const binding=name&&bindings.get(name)
          if(!binding||!active(binding.guards))return
          return {name:binding.value,refs:[binding.at,...binding.unless]}
        }
        const owner=resolve(key)
        if(!owner)continue
        if(op==='target_link_directories'){
          if(!skip&&declared.has(owner.name)){
            if(!dirs.has(owner.name))dirs.set(owner.name,[])
            dirs.get(owner.name)!.push(at('目标链接搜索目录'))
          }
          continue
        }
        if(op!=='target_link_libraries'){
          if(argv.some(v=>/^(ALIAS|IMPORTED|INTERFACE)$/.test(v)))continue
          const refs=[...guards(),...owner.refs,at('构建目标声明')]
          declared.set(owner.name,refs)
          if(op==='add_library')targets.push({root,name:owner.name,refs})
          continue
        }
        const decl=declared.get(owner.name)
        if(!decl||skip)continue
        for(const arg of argv.slice(1)){
          const lib=resolve(arg)
          if(!lib||lib.name===owner.name||/^(PRIVATE|PUBLIC|INTERFACE|debug|optimized|general)$/.test(lib.name))continue
          local.push({root,name:lib.name,search:dirs.get(owner.name)?.slice(),refs:[at('链接声明 · 提供方待核对'),...new Set([...decl,...guards(),...lib.refs])]})
        }
      }
      if(skip||scope.length||bad||macro)continue
      for(const target of targets){
        if(!providers.has(target.name))providers.set(target.name,[])
        providers.get(target.name)!.push(target)
      }
      uses.push(...local)
    }
  }
  const results:ConditionalLink[]=[]
  for(const use of uses){
    const sites=providers.get(use.name)
    if(sites?.length!==1||sites[0].root===use.root)continue
    const provider=sites[0]
    // A bare library token can refer to a system or bundled duplicate.
    // Require a separate search-path witness naming the provider subtree.
    const folder=tree.nodes.get(provider.root)?.path
    if(!folder)continue
    const search=use.search?.find(s=>s.text.split('#')[0].includes('/'+folder+'/'))
    if(!search)continue
    results.push({source:use.root,target:provider.root,name:use.name,sources:[...use.refs,search,...provider.refs]})
  }
  return results
}
