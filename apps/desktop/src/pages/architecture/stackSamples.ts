import {codeLines} from './stackFeatures'
import type {StackFeature} from './stackModel'

// A preview is not an entry-point or binding claim. Accept only self-contained
// declarations. Discard incomplete, ambiguous or long bodies instead of taking
// the next few lines (which can include a different symbol).
function complete(lines:string[],at:number){
  let depth=0,opened=false
  for(let n=at;n<Math.min(at+7,lines.length);n++){
    const line=lines[n]
    if(line.length>150||/["'\x60]|\/\/|\/\*|\*\//.test(line))return
    if(n===at+1&&!opened&&!/^\s*\{/.test(line))return
    for(const [pos,ch] of Array.from(line).entries()){
      if(ch==='{'){opened=true;depth++}
      if(ch==='}'&&--depth===0){
        if(!/^\s*;?\s*$/.test(Array.from(line).slice(pos+1).join('')))return
        return lines.slice(at,n+1).join('\n').trimEnd()
      }
      if(depth<0)return
    }
    if(!opened&&/;\s*$/.test(line))return line.trimEnd()
  }
}

export function stackSamples(repo:string,commit:string,paths:Set<string>,texts?:Record<string,string>){
  const output:{feature:StackFeature;score:number}[]=[]
  if(!texts)return []
  const seen=new Set<string>()
  let files=0
  for(const path of paths){
    if(!/\.(cj|h|hh|hpp|cpp|cc|c|ts|ets|js|java|kt|go|rs|swift)$/i.test(path)||
      /(?:^|\/)(?:(?:unit|system|integration)?tests?|fixtures|mock|examples?|third_party|vendor|benchmarks?|samples?|scripts?|cmake)(?:\/|$)/i.test(path))continue
    const root=path.split('/').slice(0,3).join('/')
    if(seen.has(root)||/(?:tests?|fixture|mock)\.\w+$/i.test(path))continue
    const raw=texts[[repo,commit,path].join('/')]
    if(!raw)continue
    if(++files>512)break
    const lines=raw.slice(0,64000).split('\n')
    if(raw.length>64000)lines.pop()
    let best=0,at=-1,name='',text=''
    const visible=codeLines(lines,path.split('.').at(-1)!.toLowerCase())
    for(const [index,line] of visible.entries()){
      if(line.length>150)continue
      const declaration=line.match(/^(?:(?:public|open|static|pub|export|abstract|sealed|final|async|inline|unsafe|virtual|const)\s+)*(?:class|trait|interface|struct|func|fn|function|enum(?:\s+class)?)\s+([\p{L}_][\p{L}\d_]*)\s*(?=[{(:<]|$)/u)
      const main=line.match(/^(?:(?:public|static|int|void|signed|auto|func|fn)\s+)+(main)\s*\(/)
      if(!main&&!declaration)continue
      const body=complete(lines,index)
      if(!body)continue
      const score=(main?5:/\b(?:public|pub|export)\b/.test(line)?3:1)+(body.includes('\n')?2:0)+(/\.(h|hpp|hh)$/.test(path)?0:1)
      if(score>best){best=score;at=index;name=(main??declaration)![1];text=body}
    }
    if(at<0)continue
    seen.add(root)
    output.push({score:best,feature:{kind:'源码片段',name,sources:[{repo,commit,path,line:at+1,
      endLine:at+text.split('\n').length,text,label:'源码片段'}]}})
    if(output.length===24)break
  }
  return output.sort((a,b)=>b.score-a.score||a.feature.sources[0].line-b.feature.sources[0].line).map(x=>x.feature)
}
