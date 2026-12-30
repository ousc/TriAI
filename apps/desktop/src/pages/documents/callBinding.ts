import type {FileEntry} from './library'
import {sourceTokens,type SourceToken} from './sourceTokens'
import {grammarFor} from './grammarMap'

type Site={symbol:string;line:number;column:number}
type Range=[number,number]
type Binding={type?:string}
const identifier=/^[$_\p{ID_Start}][$\p{ID_Continue}]*$/u
const typeLeaders=new Set(['class','struct','enum','object','trait','interface','namespace','extension','protocol','actor','union','impl','module','contract'])
const locals=new Set(['let','var','const','val','auto','mut','local','final'])
const notType=new Set(['return','throw','await','yield','try','case','new','else','in','if','as','typeof','defer','go','catch','for','while'])
const at=(token:Pick<SourceToken,'line'|'column'>)=>token.line+':'+token.column

function index(file:FileEntry){
  const language=grammarFor(file.name)
  const py=language==='python', go=language==='go', rust=language==='rust'
  const indentation=py||language==='ruby'||language==='elixir'
  const ts=sourceTokens(file.name,file.md)
  const n=(i:number)=>ts[i]?.name??''
  const pos=new Map<string,number>(),pairs=new Map<number,number>()
  const parent:number[]=[],stack:number[]=[],indents:number[]=[]
  const bindings=new Map<number,Map<string,number[]>>()
  const lines=file.md.split('\n')
  let first=0
  for(let i=0;i<ts.length;i++){
    if(i===0||ts[i].line!==ts[i-1].line){
      if(indentation){
        while(indents.length && ts[i].column<=ts[indents.at(-1)!].column)indents.pop()
        if(i>0 && ts[i].column>ts[first].column)indents.push(first)
      }
      first=i
    }
    pos.set(at(ts[i]),i)
    const token=n(i)
    if(['}',')',']'].includes(token)){
      const start=stack.pop()
      if(start===undefined||n(start)!==({'}':'{',')':'(',']':'['} as Record<string,string>)[token])return
      pairs.set(start,i);pairs.set(i,start)
    }
    parent[i]=stack.at(-1)??indents.at(-1)??-1
    if(identifier.test(token)){
      let names=bindings.get(parent[i])
      if(!names)bindings.set(parent[i],names=new Map())
      let uses=names.get(token)
      if(!uses)names.set(token,uses=[])
      uses.push(i)
    }
    if(['{','(','['].includes(token))stack.push(i)
  }
  if(stack.length)return
  function scopes(i:number){
    const chain:number[]=[]
    for(let k=parent[i];k>=0;k=parent[k])if(n(k)!=='('&&n(k)!=='[')chain.push(k)
    return [...chain,-1]
  }
  function owner(scope:number){
    if(scope<0)return ''
    if(indentation)return typeLeaders.has(n(scope))?n(scope+1):''
    for(let j=scope-1;j>=0&&j>=scope-96;j--){
      if([';','{','}','=','=>',')'].includes(n(j)))break
      if(typeLeaders.has(n(j))){
        if(n(j)==='class'&&n(j-1)==='<')continue
        if(n(j)==='impl'){
          let start=j+1
          if(n(start)==='<')while(start<scope&&n(start++)!=='>'){/* type parameters */}
          for(let k=start;k<scope;k++)if(n(k)==='for')start=k+1
          return n(start)
        }
        return identifier.test(n(j+1))?n(j+1):''
      }
    }
    return ''
  }
  function args(start:number):Range[]|undefined{
    if(n(start)!=='(')return
    const end=pairs.get(start)
    if(end===undefined)return
    const out:Range[]=[]
    let a=start+1,angle=0
    for(let i=a;i<end;i++){
      if(['(','[','{'].includes(n(i)))i=pairs.get(i)!
      else if(n(i)==='<')angle++
      else if(n(i)==='>')angle--
      else if(n(i)===','&&!angle){out.push([a,i]);a=i+1}
    }
    if(angle)return
    if(a<end)out.push([a,end])
    return out
  }
  function parameter([a,b]:Range){
    while(['const','ref','out','mut','var','let','final','in','public','private','&'].includes(n(a)))a++
    let optional=false
    for(let j=a;j<b;j++)if(n(j)==='='){optional=true;b=j;break}
    const colon=ts.slice(a,b).findIndex(t=>t.name===':')
    if(colon>=0){
      const key=a+colon-1
      return {key:n(key)==='?'?key-1:key,type:n(a+colon+1),optional:optional||n(key)==='?'}
    }
    if(go)return {key:a,type:n(a+1)==='*'?n(a+2):n(a+1),optional}
    return {key:b-1,type:b-a>1?n(a):undefined,optional}
  }
  function receiver(i:number){
    if(go&&n(i-1)===')'){
      const start=pairs.get(i-1)!
      if(n(start-1)==='func')return parameter([start+1,i-1])
    }
    if(n(i-1)==='::'&&identifier.test(n(i-2)))return {key:-1,type:n(i-2)}
  }
  function container(i:number){
    const frames=scopes(i)
    return {frames,owner:frames.map(owner).find(Boolean)??''}
  }
  function enclosing(frames:number[]){
    for(const scope of frames){
      if(scope===-1||owner(scope))continue
      if(indentation&&['def','defp','async'].includes(n(scope)))return scope+(n(scope)==='async'?2:1)
      if(n(scope)!=='{')continue
      for(let k=scope-1;k>=scope-60&&k>=0;k--){
        if([';','{','}'].includes(n(k)))break
        if(n(k)!==')')continue
        const start=pairs.get(k)!
        if(n(start-1)==='=>'||['if','for','while','switch','catch','match','when'].includes(n(start-1)))break
        if(identifier.test(n(start-1)))return start-1
      }
    }
    return -1
  }
  function resolve(site:Site,declarations:readonly SourceToken[]){
    if(!identifier.test(site.symbol))return
    const call=pos.get(at(site))??-1
    if(call<0||n(call)!==site.symbol)return
    const actual=args(call+1)
    if(!actual)return
    const {frames,owner:outer}=container(call)
    const caller=enclosing(frames)
    const recv=receiver(caller)
    const self=recv?.type??outer
    const params=caller<0?[]:args(caller+1)?.map(parameter)??[]
    function binding(name:string):Binding|undefined{
      for(const scope of frames){
        const matches=bindings.get(scope)?.get(name)??[]
        for(let k=matches.length-1;k>=0;k--){
          const i=matches[k]
          if(i>=call)continue
          if(locals.has(n(i-1))||n(i+1)===':'&&identifier.test(n(i+2))){
            if(n(i+1)===':')return {type:n(i+2)}
            if(go&&identifier.test(n(i+1)))return {type:n(i+1)}
            return {type:n(i+1)==='='&&n(i+2)==='new'?n(i+3):undefined}
          }
          if(n(i+1)==='='&&n(i+2)!=='=' || n(i+1)===':'&&n(i+2)==='=')return {}
          if(identifier.test(n(i-1))&&!notType.has(n(i-1))&&[';',',','='].includes(n(i+1)))return {type:n(i-1)}
        }
        if(scope>=0&&scope<caller)continue
        const param=params.find(p=>n(p.key)===name)
        if(param)return {type:param.type}
        if(recv&&n(recv.key)===name)return {type:recv.type}
      }
    }
    const qualified=['.','::','->'].includes(n(call-1))
    let target=''
    if(qualified){
      const obj=n(call-2)
      if(!identifier.test(obj)||['.','::','->','?'].includes(n(call-3)))return
      const local=binding(obj)
      target=['this','self','Self','$this'].includes(obj)?self:local?local.type??'':obj
      if(!target||!identifier.test(target))return
      if((language==='cpp'||/\.h$/i.test(file.name))&&n(call-1)!=='::'&&obj!=='this'&&!local)return
    }else if(binding(site.symbol))return
    // Separate local members from module-level functions before comparing overloads.
    const candidates=[]
    for(const head of declarations){
      if(head.name!==site.symbol)continue
      const i=pos.get(at(head))
      if(i===undefined||n(i)!==head.name||i===call)continue
      const frame=scopes(i)[0]
      const type=receiver(i)?.type??owner(frame)
      if(qualified){
        if(type!==target)continue
      }else if(type){
        if(type!==self||py||go||rust||language==='typescript'||language==='javascript')continue
      }else if(!frames.includes(frame))continue
      const formal=args(i+1)
      if(!formal)return
      const ps=formal.map(parameter)
      if((py||rust)&&n(ps[0]?.key)==='self'&&qualified)ps.shift()
      if(ps.length===1&&n(ps[0].key)==='void'&&language==='c')ps.pop()
      candidates.push({head,ps,rank:qualified?0:frames.indexOf(frame)})
    }
    if(!candidates.length)return
    const rank=candidates.reduce((best,c)=>Math.min(best,c.rank),Infinity)
    const actualTypes=actual.map(([a,b])=>{
      if(n(a)==='#literal'&&b===a+1){
        const q=lines[ts[a].line-1][ts[a].column-1]
        if(q==='"'||q==="'"&&['javascript','typescript','python'].includes(language??''))return 'string'
      }
      if(['true','false','True','False'].includes(n(a)))return 'bool'
      if(b===a+1&&identifier.test(n(a)))return binding(n(a))?.type
      if(ts.slice(a,b).every(t=>/^\d$/.test(t.name)))return '#integer'
    })
    const matches=candidates.filter(({ps,rank:r})=>r===rank&&ps.length>=actual.length&&ps.slice(actual.length).every(p=>p.optional)&&
      actualTypes.every((type,j)=>{
        const expected=ps[j].type
        if(!type||!expected||type===expected)return true
        if(type==='#integer')return /^(?:[uUiI]nt\d*|[iu]\d+|number|long|short|Integer)$/.test(expected)
        if(type==='string')return /^(?:String|string|str)$/.test(expected)
        if(type==='bool')return /^(?:Bool|Boolean|bool|boolean)$/.test(expected)
        return false
      }))
    return matches.length===1?matches[0].head:undefined
  }
  return resolve
}
const cache=new WeakMap<FileEntry,ReturnType<typeof index>>()
export function resolveLocal(file:FileEntry,site:Site,declarations:readonly SourceToken[]):SourceToken|undefined{
  if(!cache.has(file))cache.set(file,index(file))
  return cache.get(file)?.(site,declarations)
}
