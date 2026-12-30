import {validateHierarchy} from "./hierarchy"
import type {AtlasSnapshot} from '../../api/atlasData'
import {categories} from '../repositories/atlas/atlasModel'

export type Knowledge=AtlasSnapshot & {texts:Record<string,string>}
const oid=(s:string)=>typeof s==='string'&&/^(?:[a-f0-9]{40}|[a-f0-9]{64})$/.test(s)
const safe=(s:string)=>typeof s==='string'&&!/[\\\p{Cc}]/u.test(s)&&s.split('/').every(v=>v&&v!=='.'&&v!=='..')
function ensure(value:unknown):asserts value{
  if(!value)throw Error('知识包中的仓库、版本或引文不一致，请重新导出。')
}
// Decode one link, one repository or one source file at a time. JSON.parse
// still checks every complete member, including escaped paths and excerpts.
// Never materialize a second copy of the entire uncompressed archive.
export async function decodeKnowledge(file:Blob){
  const reader=file.stream().pipeThrough(new DecompressionStream('gzip'))
    .pipeThrough(new TextDecoderStream('utf-8',{fatal:true})).getReader()
  const data:Record<string,unknown>=Object.create(null)
  const punct=/["{}\[\],]/g
  const string=/["\\]/g
  let depth=0,quoted=false,escape=false,started=false,finished=false
  let pending='',needMember=false
  let container:unknown[]|Record<string,unknown>|undefined
  function put(target:Record<string,unknown>,key:string,value:unknown){
    ensure(!Object.hasOwn(target,key))
    target[key]=value
  }
  function member(last:boolean){
    if(!pending.trim()&&last&&!needMember)return
    if(Array.isArray(container))container.push(JSON.parse(pending))
    else {
      const fields=Object.entries(JSON.parse('{'+pending+'}'))
      ensure(fields.length===1)
      put(container??data,fields[0][0],fields[0][1])
    }
    needMember=!last
  }
  try{
    for(;;){
      const {done,value}=await reader.read()
      if(done)break
      let start=0,index:number=escape?1:0
      escape=false
      while(index<value.length){
        const pattern=quoted?string:punct
        pattern.lastIndex=index
        const match=pattern.exec(value)
        if(!match)break
        const token=match[0]
        index=match.index+1
        if(token==='"'){quoted=!quoted;continue}
        if(token==='\\'){escape=index===value.length;index++;continue}
        const opening=token==='{'||token==='['
        if(opening&&depth>=2){depth++;continue}
        if(!opening&&depth>2){if(token!==',')depth--;continue}
        pending+=value.slice(start,match.index)
        start=index
        if(!started){
          ensure(!pending.trim()&&token==='{')
          started=true
          depth=1
        }else if(opening){
          ensure(depth===1&&!container)
          const keys=Object.keys(JSON.parse('{'+pending+'null}'))
          ensure(keys.length===1)
          container=token==='['?[]:Object.create(null)
          put(data,keys[0],container)
          needMember=false
          depth++
        }else if(depth===1&&container){
          ensure(!pending.trim()&&(token===','||token==='}'))
          container=undefined
          needMember=token===','
          if(token==='}')depth--
        }else {
          if(token!==',')ensure(token===(Array.isArray(container)?']':'}'))
          member(token!==',')
          if(token!==',')depth--
        }
        pending=''
        ensure(!finished)
        finished=depth===0
      }
      pending+=value.slice(start)
    }
    ensure(finished&&!pending.trim())
    return readKnowledge(data)
  }finally{await reader.cancel()}
}

// No network or local repository access. Validate both locations against the
// included immutable text, not a same-named file in the user's workspace.
export function readKnowledge(raw:unknown):Knowledge{
  const data=raw as Knowledge & {schema:string}
  ensure(data?.schema==='triai.atlas/1'&&oid(data.release))
  return validateSnapshot(data)
}

// Live readers carry a service release identifier, not the package digest.
// Both sources must bind declarations and hierarchy quotes to the same files.
export function validateSnapshot(data:Knowledge):Knowledge{
  ensure(Array.isArray(data.repositories)&&data.repositories.length&&
    Array.isArray(data.links)&&data.texts&&typeof data.texts==='object')
  const files=new Map<string,Set<string>>()
  const pins=new Map<string,string>()
  const repositories=data.repositories.map(({repo,commit,web,files:paths})=>{
    ensure(safe(repo)&&!repo.includes('/')&&!files.has(repo)&&oid(commit)&&Array.isArray(paths)&&paths.every(safe))
    files.set(repo,new Set(paths))
    pins.set(repo,commit)
    ensure(files.get(repo)?.size===paths.length)
    return {repo,commit,files:paths,web:typeof web==='string'?web:undefined}
  })
  const references=new Map<string,{num:number;end:number;quote:string}[]>()
  function check(repo:string,commit:string,path:string,num:number,last:number|undefined,quote:string){
    ensure(files.get(repo)?.has(path)&&oid(commit)&&Number.isSafeInteger(num)&&num>0&&typeof quote==='string'&&quote.trim())
    const key=[repo,commit,path].join('/')
    const body=data.texts[key]
    ensure(typeof body==='string')
    const end=last??num+quote.split('\n').length-1
    ensure(Number.isSafeInteger(end)&&end>=num)
    if(!references.has(key))references.set(key,[])
    references.get(key)!.push({num,end,quote})
  }
  for(const e of data.links){
    ensure(e&&Object.hasOwn(categories,e.kind)&&typeof e.resource==='string'&&(e.relation==null||typeof e.relation==='string')&&e.count===1&&['candidate','verified'].includes(e.status))
    check(e.source,e.sourceCommit,e.from,e.line,e.sourceLastLine,e.text)
    check(e.target,e.targetCommit,e.to,e.endLine,e.targetLastLine,e.targetText)
  }
  if(data.architecture!==undefined){
    ensure(Array.isArray(data.architecture))
    for(const f of data.architecture){
      ensure(f.stage==='AR02'&&files.has(f.repo)&&typeof f.subject==='string'&&typeof f.object==='string'&&typeof f.kind==='string'&&
        typeof f.condition==='string'&&typeof f.status==='string'&&f.attrs&&Object.values(f.attrs).every(v=>typeof v==='string')&&
        Array.isArray(f.evidence)&&f.evidence.length)
      if(f.attrs.members!==undefined){
        const members=JSON.parse(f.attrs.members)
        ensure(Array.isArray(members)&&members.every(path=>files.get(f.repo)?.has(path)))
      }
      for(const e of f.evidence){
        ensure(e.file.repo===f.repo&&pins.get(f.repo)===e.file.commit)
        check(f.repo,e.file.commit,e.file.path,e.line,undefined,e.text.replace(/\r\n/g,'\n'))
      }
    }
  }
  if(data.hierarchy!==undefined)validateHierarchy(data.hierarchy,data.architecture??[],pins,files,check)
  // Keep split lines alive for only one file, regardless of archive size.
  for(const [key,rows] of references){
    const source=data.texts[key].split('\n')
    for(const {num,end,quote} of rows)
      ensure(end<=source.length&&source.slice(num-1,end).join('\n').includes(quote.trim()))
  }
  return {release:data.release,repositories,links:data.links,texts:data.texts,warnings:[],...(data.hierarchy?{hierarchy:data.hierarchy}:{}),...(data.architecture?{architecture:data.architecture}:{})}
}
