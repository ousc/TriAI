export {isSourcePath} from './outline'
import {isSourcePath, outline, type OutlineContext, type OutlineEntry} from './outline'
import {sourceTokens} from './sourceTokens'

export type ArchiveSymbol = import('./library').ExtractedSymbol
export type Word = {name:string; column:number; origin:'archive'|'candidate'}

const identifier=/^[$_\p{ID_Start}][$\u200c\u200d\p{ID_Continue}]*$/u
const reserved=new Set(('if for while do switch case default when where match catch throw throws try else return '+
  'sizeof alignof alignas offsetof typeof decltype typeid requires static_assert assert noexcept '+
  'const_cast dynamic_cast static_cast reinterpret_cast operator new delete super this self '+
  'class interface trait enum impl extend extends implements struct union namespace typedef type using '+
  'func function fn fun def macro quote unsafe defer with in is as let var const val mut '+
  'public protected private static final open override abstract virtual explicit inline export import '+
  'await async yield break continue synchronized true false null nullptr void int float double bool '+
  'protocol actor self typealias package delegate struct finally def elif except pass lambda defer ' +
  'unsigned signed long short char byte auto boolean number string any unknown never').split(' '))

type Occurrence={name:string;line:number;column:number;kind:'declaration'|'call'|'occurrence';typeUse?:boolean}
export function symbolOccurrences(path:string,body:string,status?:{truncated:boolean}):Occurrence[]{
  const details=new Map<OutlineEntry,OutlineContext>()
  const tokens=sourceTokens(path,body,status)
  outline(path,body,details,tokens)
  const at=(i:number)=>tokens[i]?.name ?? ''
  const definitions=new Set<number>()
  const signature=new Int32Array(tokens.length+1)
  for(const {index,open,close} of details.values()){
    definitions.add(index)
    if(open!==undefined && close!==undefined){
      signature[open+1]++
      signature[close]--
    }
  }
  function invocation(i:number) {
    if(at(i)==='(')return true
    if(at(i)==='?'&&at(i+1)==='.'&&at(i+2)==='(')return true
    if(at(i)==='::')i++
    const left=at(i)
    if(left!=='<'&&!(left==='['&&/\.go$/i.test(path)))return false
    const right=left==='<'?'>':']'
    let depth=0
    for(let j=i;j<tokens.length&&j<i+128;j++){
      if(at(j)===left)depth++
      if(at(j)===right && --depth===0)return at(j+1)==='('
      if([';','{','}','='].includes(at(j)))return false
    }
    return false
  }
  const shell=/\.(?:sh|bash|zsh)$/i.test(path)
  const rows:Occurrence[]=[]
  let signatureDepth=0
  for(const [i,token] of tokens.entries()){
    signatureDepth+=signature[i]
    const {name,line,column}=token
    const declaration=definitions.has(i) && signatureDepth===0
    if(name.length>256 || !identifier.test(name) || reserved.has(name)&&!declaration)continue
    const prev=at(i-1),next=at(i+1)
    const typeUse=['new','extends','implements','instanceof','as','is','impl'].includes(prev) ||
      next==='::'&&at(i+2)!=='<' ||
      (prev===':' && /\.(?:cj|ets|[cm]?tsx?|rs|kts?|swift|pyi?)$/i.test(path) &&
        ['(', ',', 'let','var','const','val',')'].includes(at(i-3)))
    const command=shell && next!=='=' && (tokens[i-1]?.line!==line ||
      [';','{','|','&','then','do'].includes(prev)) && !['fi','do','then','done','esac','function'].includes(name)
    const call=command || signatureDepth===0 && !['@','#','let','var','val','const'].includes(prev) && invocation(i+1)
    const row:Occurrence={name,line,column,kind:declaration?'declaration':call?'call':'occurrence'}
    if(typeUse)row.typeUse=true
    rows.push(row)
  }
  return rows
}

// A source range is actionable only at its own position. Archive metadata
// cannot turn arbitrary locals or parameter declarations into targets.
export function sourceTargets(path:string, lines:string[], symbols?:readonly ArchiveSymbol[]){
  const archived=symbols?.length ? new Map(symbols.map(s=>[s.line+':'+s.column,s] as const)) : undefined
  const byLine=new Map<number,Word[]>()
  const lexical=isSourcePath(path)?symbolOccurrences(path,lines.join('\n')):[]
  for(const {name,line,column,kind,typeUse} of lexical){
    const proof=archived?.get(line+':'+column)
    const verified=proof?.symbol===name && (proof.kind===kind || proof.kind==='call'&&kind==='declaration')
    if(!verified && kind!=='declaration' && !typeUse && (kind!=='call'||archived))continue
    const target:Word={name,column,origin:verified && (proof.provenance??'archive')==='archive' && proof.indexed!==false?'archive':'candidate'}
    const row=byLine.get(line)
    if(row)row.push(target)
    else byLine.set(line,[target])
  }
  // Some grammars recognize declarations that the fallback lexer cannot parse.
  // A parser role is navigable but does not imply a published binding.
  for (const item of archived?.values() ?? []) {
    const {line,column,symbol,provenance}=item
    if (provenance!=='tree-sitter' || !identifier.test(symbol) || symbol.length>256 ||
        !Number.isSafeInteger(column) || column<1 || !lines[line-1]?.startsWith(symbol,column-1)) continue
    const row=byLine.get(line) ?? []
    if(!row.some(word=>word.column===column)){
      row.push({name:symbol,column,origin:'candidate'})
      byLine.set(line,row)
    }
  }
  for(const row of byLine.values())row.sort((a,b)=>a.column-b.column)
  return byLine
}
