/// <reference types="node" />
import {Language,Parser} from 'web-tree-sitter'
import bashUrl from '@lumis-sh/wasm-bash/tree-sitter-bash.wasm?url'
import cppUrl from '@lumis-sh/wasm-cpp/tree-sitter-cpp.wasm?url'
import {normalizeCpp} from './cppNormalize'
import {cppBranches} from './cppBranches'
import {bodyGraph} from './bodyGraph'
import {grammarFor} from './grammarMap'
import {extractTree} from './grammarSymbols'
import runtimeUrl from 'web-tree-sitter/tree-sitter.wasm?url'
import qlUrl from './grammars/tree-sitter-ql.wasm?url'
import elmUrl from '@lumis-sh/wasm-elm/tree-sitter-elm.wasm?url'

import luaUrl from '@lumis-sh/wasm-lua/tree-sitter-lua.wasm?url'
import yamlUrl from '@lumis-sh/wasm-yaml/tree-sitter-yaml.wasm?url'
import tlaplusUrl from '@lumis-sh/wasm-tlaplus/tree-sitter-tlaplus.wasm?url'

const overrides=new Map([['bash',bashUrl],['cpp',cppUrl],['elm',elmUrl],['lua',luaUrl],['yaml',yamlUrl],['tlaplus',tlaplusUrl]])
const server=import.meta.env.SSR?await Promise.all([import('node:module'),import('node:fs/promises')]):undefined
const assets=import.meta.glob<string>('/node_modules/tree-sitter-wasms/out/tree-sitter-*.wasm',{query:'?url',import:'default',eager:true})
const parsers=new Map<string,Promise<Parser>>()
let ready:Promise<void>|undefined

async function bytes(name:string,url:string){
  if(server){
    const [{createRequire},{readFile}]=server
    return new Uint8Array(await readFile(createRequire(import.meta.url).resolve(name)))
  }
  if(!url)throw Error('Unknown grammar')
  const response=await fetch(url)
  if(!response.ok)throw Error('Grammar unavailable')
  return new Uint8Array(await response.arrayBuffer())
}
async function load(grammar:string){
  ready??=bytes('web-tree-sitter/tree-sitter.wasm',runtimeUrl).then(wasmBinary=>Parser.init({wasmBinary}))
  await ready
  const name='tree-sitter-wasms/out/tree-sitter-'+grammar+'.wasm'
  const payload=grammar==='ql'?await bytes('./grammars/tree-sitter-ql.wasm',qlUrl):overrides.has(grammar)?await bytes('@lumis-sh/wasm-'+grammar+'/tree-sitter-'+grammar+'.wasm',overrides.get(grammar)!):
    await bytes(name,assets['/node_modules/'+name])
  const lang=await Language.load(payload)
  const parser=new Parser()
  try{return parser.setLanguage(lang)}catch(error){parser.delete();throw error}
}

async function parseUnit(grammar:string,body:string,path?:string){
  let pending=parsers.get(grammar)
  if(!pending){
    pending=load(grammar).catch(error=>{parsers.delete(grammar);throw error})
    parsers.set(grammar,pending)
  }
  const parser=await pending
  // A final preprocessor line can end at EOF in a Git blob.
  if((grammar==='cpp'||grammar==='c')&&!body.endsWith('\n'))body+='\n'
  const tree=parser.parse(body)
  if(!tree)return
  try{
    const items=extractTree(tree,body,grammar)
    return {grammar,items,partial:tree.rootNode.hasError,rows:path?bodyGraph(tree,items,grammar,path):undefined}
  }finally{tree.delete()}
}

export async function parseSymbols(path:string,body:string,functions=false){
  const owner=functions?path:undefined
  const grammar=grammarFor(path)
  if(!grammar||body.length>2_000_000)return
  const original=await parseUnit(grammar,body,owner)
  // Zsh prompt expansion used to obtain the sourced script path.
  if(grammar==='bash'&&original?.partial&&body.includes('${(%):-%N}')){
    const shell=await parseUnit(grammar,body.replaceAll('${(%):-%N}',"'        '"),owner)
    if(shell&&!shell.partial)return shell
  }
  if(!original?.partial||!['c','cpp'].includes(grammar))return original
  const normalized=normalizeCpp(body)
  const variants=cppBranches(normalized)
  const lines=body.split('\n')
  const sourceItem=(item:NonNullable<typeof original>['items'][number])=>lines[item.line-1]?.startsWith(item.name,item.column-1)
  type Rows=ReturnType<typeof bodyGraph>
  function originalRows(rows?:Rows){
    return rows?.filter(r=>lines[r.head.line-1]?.startsWith(r.head.name,r.head.column-1))
      .map(r=>({...r,calls:r.calls.filter(c=>lines[c.line-1]?.startsWith(c.symbol,c.column-1))}))
  }
  for(const lang of /\.h$/i.test(path)?['cpp','c']:[grammar]){
    if(lang!==grammar||body!==normalized){
      const result=await parseUnit(lang,normalized,owner)
      if(result&&!result.partial)return {...result,items:result.items.filter(sourceItem),rows:originalRows(result.rows)}
    }
    if(!variants.length)continue
    const merged=new Map<string,typeof original.items[number]>()
    const owners=new Map<string,Rows[number]>()
    let complete=true
    for(const variant of variants){
      const part=await parseUnit(lang,variant,owner)
      if(!part||part.partial){complete=false;break}
      for(const row of originalRows(part.rows)??[]){
        const key=row.head.line+':'+row.head.column
        const old=owners.get(key)
        if(!old)owners.set(key,row)
        else{
          const seen=new Set(old.calls.map(c=>c.line+':'+c.column))
          for(const call of row.calls)if(!seen.has(call.line+':'+call.column))old.calls.push(call)
        }
      }
      for(const item of part.items)if(sourceItem(item))merged.set(item.line+':'+item.column,item)
    }
    if(complete)return {grammar:lang,rows:functions?[...owners.values()]:undefined,items:[...merged.values()].sort((a,b)=>a.line-b.line||a.column-b.column),partial:false}
  }
  return original
}
