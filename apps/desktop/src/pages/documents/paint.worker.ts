import {Registry,INITIAL,type IRawGrammar,type IRawTheme} from 'vscode-textmate'
import {loadWASM,createOnigScanner,createOnigString} from 'vscode-oniguruma'
import wasm from 'vscode-oniguruma/release/onig.wasm?url'
import inventory from './engine/codehl.json?raw'
import cmake from './engine/cmake.json?raw'
import {grammarFor} from './grammarMap'

// Use the shipped CodeHL TextMate grammars directly for source buffers.
// Keep the grammar stack across lines, yielding between batches for navigation.
const scopes=new Map<string,string>()
const grammars=new Map<string,IRawGrammar>()
let settings:IRawTheme["settings"]=[]
for(const [aliases,scope,definition] of [...JSON.parse(inventory),['cmake','source.cmake',JSON.parse(cmake)]]){
 if(!scope){if(aliases==='light-plus.json')settings=definition.tokenColors;continue}
 grammars.set(scope,definition)
 for(const alias of aliases.toLowerCase().split('|'))if(!scopes.has(alias))scopes.set(alias,scope)
}
const registry=new Registry({
 onigLib:fetch(wasm).then(r=>r.arrayBuffer()).then(bytes=>loadWASM(bytes)).then(()=>({createOnigScanner,createOnigString})),
 theme:{settings:[{settings:{foreground:'#40536D',background:'#FFFFFF'}},...settings]},
 loadGrammar:async scope=>grammars.get(scope)??null
})
const active=new Set<number>()
self.onmessage=async({data}:{data:{id:number;name:string;lines:string[];cancel?:boolean}})=>{
 const {id,name,lines,cancel}=data
 if(cancel){active.delete(id);return}
 active.add(id)
 try{
  const base=name.split('/').pop()!.toLowerCase()
  const ext=base.split('.').pop()!
  const lang=base==='cmakelists.txt'||base.endsWith('.cmake.in')?'cmake':
    ext==='h'&&lines.some(s=>/^[ \t]*(?:namespace\s+|template\s*<|class\s+\w+\s*[:{])/.test(s))?'cpp':grammarFor(name)??ext
  const alias:Record<string,string>={javascript:'js',typescript:'ts',bash:'shell',c_sharp:'cs',jsx:'jsx',make:'makefile',jsonc:'comments'}
  const scope=scopes.get(ext==='jsx'?'jsx':alias[lang]??lang)??scopes.get(ext)
  if(!scope)throw Error('NO_GRAMMAR')
  const grammar=await registry.loadGrammar(scope)
  if(!grammar)throw Error('NO_GRAMMAR')
  const colors=registry.getColorMap()
  let stack=INITIAL
  const rows=[]
  let start=performance.now()
  for(const line of lines){
   if(!active.has(id))return
   const {tokens,ruleStack}=grammar.tokenizeLine2(line,stack)
   stack=ruleStack
   const row=[]
   for(let i=0;i<tokens.length;i+=2){
    const meta=tokens[i+1]
    const color=colors[(meta>>>15)&511]
    row.push({end:tokens[i+2]??line.length,blocked:!!(meta&0x300),color:color==='#40536D'?'':color})
   }
   rows.push(row)
   if(performance.now()-start>16){
    await new Promise(resolve=>setTimeout(resolve,0))
    start=performance.now()
   }
  }
  if(active.has(id))self.postMessage({id,rows})
 }catch{if(active.has(id))self.postMessage({id})}
 finally{active.delete(id)}
}
