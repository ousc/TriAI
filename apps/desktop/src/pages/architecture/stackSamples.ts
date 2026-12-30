import type {StackFeature} from './stackModel'

// Excerpts are navigation aids only. Never infer a call or exported symbol
// from a lexical match. Preserve the original lines for the source viewer.
export function stackSamples(repo:string,commit:string,paths:Set<string>,texts?:Record<string,string>){
  const output:StackFeature[]=[]
  if(!texts)return output
  const seen=new Set<string>()
  for(const path of paths){
    if(!/\.(cj|h|hh|hpp|cpp|cc|c|ts|ets|js|java|kt|py|go|rs|swift)$/i.test(path)||
      /(?:^|\/)(?:tests?|fixtures|mock|examples?|third_party|vendor|benchmarks?|samples?)(?:\/|$)/i.test(path))continue
    const root=path.split('/').slice(0,3).join('/')
    if(seen.has(root))continue
    const raw=texts[[repo,commit,path].join('/')]
    if(!raw)continue
    const lines=raw.slice(0,64000).split('\n')
    let best=0,at=-1,name=''
    for(const [index,line] of lines.entries()){
      if(line.length>320)continue
      const declaration=line.match(/^\s*(?:(?:public|open|static|pub|export|abstract|sealed|final|async|inline|unsafe|virtual|const)\s+)*(?:class|trait|interface|struct|func|fn|function|enum(?:\s+class)?|def|type)\s+([\p{L}_][\p{L}\d_]*)/u)
      const main=line.match(/^\s*(?:(?:public|static|int|void|signed|auto|func|fn|def)\s+)+(main)\s*\(/)
      const score=main?3:declaration?/\b(?:public|pub|export)\b/.test(line)?2:1:0
      if(score>best){best=score;at=index;name=(main??declaration)![1]}
      if(main)break
    }
    if(at<0)continue
    const text=lines.slice(at,at+5).join('\n').trimEnd()
    seen.add(root)
    output.push({kind:'源码片段',name,sources:[{repo,commit,path,line:at+1,
      endLine:at+text.split('\n').length,text,label:'源码片段'}]})
    if(output.length===24)break
  }
  return output.sort((a,b)=>Number(b.name==='main')-Number(a.name==='main'))
}
