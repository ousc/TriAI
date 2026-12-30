import {useMemo} from 'react'
import {Button} from '@/preview/ui/button'
import {outline,type OutlineEntry,type OutlineContext,type Token} from './outline'

type Selection={path:string;body:string;symbol:string;line?:number;column?:number}
type Relation={kind:string;label:string;line:number;column:number}
const cpp=/\.(?:c|cc|cxx|cpp|h|hh|hpp|hxx|java)$/i

// Only report syntax from the selected declaration. A type spelling points
// back to its clause, never to an unrelated definition with the same name.
export function structureRelations({path,body,symbol,line,column}:Selection):Relation[]{
  const details=new Map<OutlineEntry,OutlineContext>()
  const entries=outline(path,body,details)
  const hits=entries.filter(e=>e.name===symbol&&(line===undefined||line===e.line)&&(column===undefined||column===e.column))
  if(hits.length!==1)return []
  const entry=hits[0]
  const {tokens,index,owner,open,close}=details.get(entry)!
  const result:Relation[]=[]
  const add=(kind:string,token:Token,label=token.name)=>{
    result.push({kind,label,line:token.line,column:token.column})
  }
  const at=(i:number)=>tokens[i]?.name??''
  const lines=body.split('\n')
  function clause(kind:string,start:number,end:number){
    if(start>=end||!tokens[start]||!tokens[end-1])return
    const first=tokens[start],last=tokens[end-1]
    if(first.line!==last.line||end-start>96)return
    const label=lines[first.line-1].slice(first.column-1,last.column-1+last.name.length)
    if(label&&!label.includes('/*')&&!tokens.slice(start,end).some(t=>t.name==='#literal'))add(kind,first,label)
  }
  if(owner)add('所属类型',owner)
  for(const member of entries){
    if(details.get(member)?.owner===entry)add('成员',member)
  }
  if(entry.kind!=='方法'&&entry.kind!=='函数'){
    if(entry.kind==='类型')return result
    let depth=0,kind='',start=index+1
    for(let i=start;i<tokens.length&&i<index+256;i++){
      const word=at(i)
      if(word==='<'&&at(i+1)!==':'){depth++;continue}
      if(word==='>'){depth--;continue}
      if(depth)continue
      if(word==='{'||word===';'||word==='where'){
        if(kind)clause(kind,start,i)
        break
      }
      if(word==='extends'||word==='implements'||word===':'&&cpp.test(path)||word==='<'&&at(i+1)===':'){
        if(kind)clause(kind,start,i)
        kind=word==='implements'?'实现声明':word==='<'?'父类型声明':'继承声明'
        start=i+(word==='<'?2:1)
      }else if(kind&&(word===','||word==='&')){
        clause(kind,start,i);start=i+1
      }
    }
    return result
  }
  if(open===undefined||close===undefined)return result
  const cFamily=cpp.test(path)
  let depth=0,start=open+1,limit=close
  for(let i=start;i<=close;i++){
    const word=at(i)
    if(!depth&&(word===','||i===close)){
      const end=Math.min(limit,i)
      if(end>start&&!(end===start+1&&at(start)==='void')){
        const typed=tokens.slice(start,end).some(t=>t.name===':')
        clause(typed?'参数与类型':'参数声明',start,end)
      }
      start=i+1;limit=close
    }else if(!depth&&word==='=')limit=Math.min(limit,i)
    else if(['(','[','<','{'].includes(word))depth++
    else if([')',']','>','}'].includes(word)&&depth)depth--
  }
  let cursor=close+1
  while(['const','noexcept','override','final'].includes(at(cursor)))cursor++
  if(at(cursor)==='->'||at(cursor)===':'&&!cFamily){
    const begin=++cursor
    while(cursor<tokens.length&&tokens[cursor].line===tokens[begin].line&&
      !['{','}',';','=','=>','where'].includes(at(cursor)))cursor++
    clause('返回类型',begin,cursor)
  }else if(cFamily&&owner?.name!==entry.name&&at(index-1)!=='~'){
    let end=index
    while(at(end-1)==='::'&&end>1)end-=2
    let begin=end
    while(begin>0&&tokens[begin-1].line===entry.line&&
      !['{','}',';',':','=','(',')','public','private','protected','static','inline','constexpr','virtual','explicit','extern','friend','final','abstract','native','synchronized'].includes(at(begin-1)))begin--
    if(begin<end&&at(begin)!=='template'&&at(begin)!=='auto')clause('返回类型',begin,end)
  }
  return result
}

export function StructureRelations({path,body,symbol,line,column,visit}:Selection&{visit:(path:string,line:number)=>void}){
  const groups=useMemo(()=>{
    const grouped=new Map<string,Relation[]>()
    for(const edge of structureRelations({path,body,symbol,line,column})){
      const bucket=grouped.get(edge.kind)??[]
      bucket.push(edge)
      grouped.set(edge.kind,bucket)
    }
    return [...grouped]
  },[path,body,symbol,line,column])
  return <>{groups.map(([kind,links])=><section key={kind}>
    <h4>{kind} · {links.length}</h4>
    {links.map(({label,line,column})=><Button key={line+':'+column} variant="ghost" size="sm"
      title={label+' · '+path+':'+line+':'+column} onClick={()=>visit(path,line)}>
      <span>{label}</span><small>L{line}</small>
    </Button>)}
  </section>)}</>
}
