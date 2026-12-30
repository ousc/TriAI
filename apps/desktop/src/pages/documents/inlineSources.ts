import type {AtlasLink} from '../../api/atlasData'
import type {FileEntry} from './library'
import type {ManualLink,Span} from './linkStore'

export type {OpenSource} from '../repositories/atlas/atlasModel'
import type {Destination as SourceAddress} from '../repositories/atlas/atlasModel'
type Endpoint=SourceAddress & {end:number;text:string}
export type Citation={
  here:Endpoint
  there:Endpoint
  kind:string
  claim:string
  candidate:boolean
  incoming:boolean
  local?:{here:Span;there:Span}
}

const kinds:Record<string,string>={
  'gn-external':'构建依赖',call:'调用位置与声明',interface:'接口',docs:'相关章节',doccode:'对应实现',
}

export function sourceDescription(claim:string) {
  return claim.replace(/^条款实现(?=\s|$|·)/,'对应实现')
    .replace(/^历史[证正]据(?=\s|$|·)/,'来源版本').replace(/^固定版本(?=\s|$|·)/,'所选版本')
}

function valid(point:Endpoint) {
  return !!point.repo&&!!point.commit&&!!point.path&&Number.isSafeInteger(point.line)&&point.line>0&&
    Number.isSafeInteger(point.end)&&point.end>=point.line
}

export function sourceIndex(
  pin:{name:string;commit:string},
  file:FileEntry,
  rows:readonly AtlasLink[],
  local:readonly ManualLink[],
){
  const grouped=new Map<number,Citation[]>()
  const seen=new Set<string>()
  const lines=file.md.split(/\r?\n/)
  function append(item:Citation){
    const {here,there}=item
    if(!valid(here)||!valid(there)||here.repo!==pin.name||here.commit!==pin.commit||
      here.path!==file.name||here.end>lines.length)return
    const quote=lines.slice(here.line-1,here.end).join('\n')
    // Path and revision establish identity. The excerpt can be a subspan
    // (e.g. a single build label), but must agree at the recorded location.
    if(!item.local&&(!here.text?.trim()||!quote.includes(here.text.replace(/\r\n/g,'\n').trim())))return
    const key=JSON.stringify([here,there,item.kind,item.claim,item.candidate,item.incoming])
    if(seen.has(key))return
    seen.add(key)
    const bucket=grouped.get(here.line)??[]
    bucket.push(item)
    grouped.set(here.line,bucket)
  }
  for(const row of rows){
    // Local links below include both original digests and the author.
    if(row.kind==='reference')continue
    const a={repo:row.source,commit:row.sourceCommit,path:row.from,line:row.line,
      end:row.sourceLastLine??row.line+(row.text?.split('\n').length||1)-1,text:row.text}
    const b={repo:row.target,commit:row.targetCommit,path:row.to,line:row.endLine,
      end:row.targetLastLine??row.endLine+(row.targetText?.split('\n').length||1)-1,text:row.targetText}
    for(const incoming of [false,true]){
      if(incoming&&a.repo===b.repo&&a.commit===b.commit&&a.path===b.path&&a.line===b.line)continue
      append({here:incoming?b:a,there:incoming?a:b,kind:kinds[row.kind]??'关联',
        claim:sourceDescription(row.resource),candidate:row.status!=='verified',incoming})
    }
  }
  for(const row of local){
    for(const incoming of [false,true]){
      const [here,there]=incoming?[row.to,row.from]:[row.from,row.to]
      if(here.path!==file.name||here.digest!==file.digest)continue
      const address=(s:Span)=>({repo:pin.name,commit:pin.commit,path:s.path,line:s.start,end:s.end,text:''})
      append({here:address(here),there:address(there),kind:row.kind,claim:row.origin==='agent'?'Agent 添加':'手动添加',
        candidate:false,incoming,local:{here,there}})
    }
  }
  return grouped
}

// MarkIt renders a single document, including tables, links and examples.
// Resolve layout only AFTER checking the Git span. Never infer a relation
// from matching text. Hidden or ambiguous lines stay available in raw mode.
const plain=(s:string)=>s.replace(/[\s`*_~]/gu,'')
function unformat(s:string){
  return plain(s.replace(/^(?:\s*>\s*)*/,'').replace(/^\s*(?:#{1,6}|[-+*]|(?:\d+|[A-Za-z])[.)])\s+/,'')
    .replace(/\[([^\]]+)\]\([^)]*\)/g,'$1').replace(/\\([\[\]`*_])/g,'$1'))
}
export function attachInlineSources(root:HTMLElement,projected:readonly (string|undefined)[],points:ReadonlyMap<number,Citation[]>,translations=new Map<number,number>()){
  // MarkIt adds a warning inside unresolved links which the reader also hides.
  root.querySelectorAll('.link-error').forEach(el=>el.remove())
  const blocks=Array.from(root.querySelectorAll('p,li,h1,h2,h3,h4,h5,h6,pre,tr'))
    .filter(b=>!b.querySelector('p,li,pre,tr')).map(el=>({el,content:plain(el.textContent??'')}))
  const source=projected.map(s=>s?unformat(s):'')
  const code=Array.from(root.querySelectorAll('pre')).flatMap(el=>
    (el.textContent??'').split('\n').map(text=>({el,content:plain(text)})))
  const result=new Map<number,Citation[]>()
  for(const [line,items] of points){
    const shown=translations.get(line)??line
    const value=source[shown-1]
    if(!value)continue
    const exact=code.filter(c=>c.content===value)
    const matches=exact.length?exact:blocks.filter(({content})=>content.includes(value))
    if(!matches.length)continue
    // An ordinal is valid only when the same occurrences survived rendering.
    const positions=source.flatMap((s,i)=>(exact.length?s===value:s.includes(value))?[i+1]:[])
    if(matches.length!==positions.length)continue
    const block=matches[positions.indexOf(shown)]?.el
    if(!block)continue
    const marker=document.createElement('triai-source')
    marker.setAttribute('line',String(line))
    if(block.tagName==='PRE')block.after(marker)
    else if(block.tagName==='TR')block.lastElementChild?.append(marker)
    else block.append(marker)
    result.set(line,items)
  }
  return result
}
