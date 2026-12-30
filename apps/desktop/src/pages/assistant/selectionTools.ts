import {parse,type FileEntry} from '../documents/library'
import {anchor,extract,isMarkdown,links,verify,type Load,type Span,type ManualLink} from '../documents/linkStore'
import type {Provider} from './provider-state'

export type SourceLink={
  repo?:string
  scope:string;file:FileEntry;paths:readonly string[];load:Load
  search?:(query:string,signal:AbortSignal,repo?:string)=>Promise<unknown>
  cross?:(action:string,args:Record<string,unknown>,signal:AbortSignal)=>Promise<unknown>
  selection:{start:number;end:number;from:number;to:number;quote?:string}
}
type Approve=(action:string,args:Record<string,unknown>,signal:AbortSignal)=>Promise<boolean>
const crossActions=['source.discover','source.targets','source.inspect','source.relate','source.relations']
export const selectionActions=[...crossActions,'source.search','capabilities','source.list','source.read','source.link','source.links','query']
type Input=Record<string,unknown>
const only=(args:Input,fields:string[])=>Object.keys(args).every(k=>fields.includes(k))
function valid(v:unknown):v is number{return typeof v==='number'&&Number.isSafeInteger(v)&&v>0}

type Language='zh'|'en'
type Hit={path:string;commit:string;start:number;end:number;title:string;language:Language;kind:'heading'|'paragraph';text:string}
const normalize=(s:string)=>s.normalize('NFKC').toLowerCase().trim().replace(/\s+/gu,' ')

// Search is discovery only. Only source.read can issue an anchor for source.link.
async function searchDocuments(context:SourceLink,commit:string,query:string,path:string,language:Language|'all',
  limit:number,signal:AbortSignal){
  const phrase=normalize(query),words=Array.from(new Set(phrase.split(' ')))
  const hits:{score:number;hit:Hit}[]=[]
  let partial=false
  const languages:Language[]=language==='all'?['zh','en']:[language]
  const queue=context.paths.filter(p=>isMarkdown(p)&&p.startsWith(path)).values()
  function scan(file:FileEntry,lang:Language){
    const {lines,parts,projected}=parse(file,lang)
    for(const part of parts){
      const heading=part.level>0
      const title=heading?normalize(part.title):''
      const add=(kind:Hit['kind'],start:number,end:number,body:string)=>{
        const text=normalize(body)
        if(!text||!words.some(w=>text.includes(w))||!words.every(w=>text.includes(w)||title.includes(w)))return
        const score=(kind==='heading'?10:0)+(text===phrase?5:text.includes(phrase)?3:words.every(w=>text.includes(w))?2:1)
        if(hits.length>=limit&&hits[limit-1].score>score){partial=true;return}
        const path=file.name
        if(hits.some(r=>r.hit.path===path&&r.hit.start===start&&r.hit.end===end))return
        const raw=lines.slice(start-1,end).join('\n')
        const index=Math.max(0,normalize(raw).indexOf(words[0])-50)
        const hit={path,commit,start,end,kind,language:lang,title:part.title.slice(0,140),text:raw.slice(index,index+240)}
        hits.push({hit,score})
        hits.sort((a,b)=>b.score-a.score||a.hit.path.localeCompare(b.hit.path)||a.hit.start-b.hit.start)
        if(hits.length>limit){partial=true;hits.pop()}
      }
      if(heading)add('heading',part.line,part.line,part.title)
      let begin=part.line-1+Number(heading)
      for(let i=begin;i<=part.end;i++){
        const line=i<part.end?projected[i]?.trim():undefined
        if(line&&i-begin<20&&!/^(?:\||[-+*]\s|\d+[.)]\s)/.test(line))continue
        if(i>begin)add('paragraph',begin+1,i,projected.slice(begin,i).join(' '))
        begin=line?i:i+1
      }
    }
  }
  async function worker(){
    for(const name of queue){
      signal.throwIfAborted()
      let file:FileEntry
      try{file=await context.load(name)}
      catch(error){
        signal.throwIfAborted()
        if(['FORBIDDEN','STALE'].includes(error instanceof Error?error.message:String(error)))throw error
        partial=true
        continue
      }
      signal.throwIfAborted()
      if(file.name!==name)throw Error('STALE')
      for(const lang of languages)scan(file,lang)
    }
  }
  await Promise.all(Array.from({length:4},worker))
  return {local:hits.map(x=>x.hit),partial}
}

export async function saveAgentLink(scope:string,kind:ManualLink['kind'],from:Span,to:Span,
  provider:Provider,signal:AbortSignal,selection?:{from:number;to:number}){
  const id=JSON.stringify(['agent',kind,from,to,selection??null])
  const row:ManualLink={id,scope,origin:'agent',kind,from,to,created:Date.now(),provider,
    ...(selection?{selections:[selection]}:{})}
  signal.throwIfAborted()
  const stored=await links(scope,row,signal)
  signal.throwIfAborted()
  if(!stored.some(item=>item.id===id&&item.origin==='agent'))throw Error('STALE')
  return {id,origin:'agent',kind,from,to,saved:true}
}

// Captured by the viewer, never acquired from the model or inferred from filenames.
export function selectionTools(context:SourceLink,provider:Provider,approve:Approve){
  const {scope,file,load,paths,selection}=context
  const keys:unknown=JSON.parse(scope)
  if(!Array.isArray(keys)||![2,3].includes(keys.length)||!keys.every(k=>typeof k==='string'&&k)||
    !/^(?:[a-f0-9]{40}|[a-f0-9]{64})$/.test(keys.at(-1))||!paths.includes(file.name))throw Error('请选择已授权的仓库文件')
  const commit=keys.at(-1) as string
  const {start,end,from,to}=selection
  if(!valid(start)||!valid(end)||!Number.isSafeInteger(from)||from<0||!valid(to)||to<=from||to>file.md.length||
    file.md.slice(0,from).split('\n').length!==start||file.md.slice(0,to-1).split('\n').length!==end||
    !file.md.slice(from,to).trim()||(selection.quote!==undefined&&selection.quote!==file.md.slice(from,to)))
    throw Error('选段已变化，请重新划选')
  const issued=new Map<string,{span:Span;text:string}>()
  const inspected=new Map<string,Input>()
  let nextHandle=0
  const denied={error:'操作已取消，请停止'}
  let cancelled=false
  const invalid={error:'参数无效，请按选区工具协议调用'}
  return async(action:string,args:Input,signal:AbortSignal)=>{
    signal.throwIfAborted()
    if(cancelled)return denied
    if(action==='capabilities')return {actions:selectionActions.filter(a=>context.cross||!crossActions.includes(a)),selection:{commit,path:file.name,start,end}}
    if(!selectionActions.includes(action))return invalid
    const confirm=async(detail:Input)=>{
      if(!(await approve(action,{commit,...detail},signal))){cancelled=true;return false}
      signal.throwIfAborted()
      return true
    }
    if(action==='source.search'){
      const {query,path='',language='all',limit=8,repo}=args
      if(!only(args,['query','path','language','limit','repo'])||
        typeof query!=='string'||!query.trim()||query.length>256||
        typeof path!=='string'||path.length>4096||!valid(limit)||limit>20||
        (language!=='all'&&language!=='zh'&&language!=='en')||
        (repo!==undefined&&(!context.search||typeof repo!=='string'||!repo.trim()||repo.length>512)))return invalid
      if(!await confirm({query,path,language,limit,repo,workspace:!!context.search}))return denied
      await verify(load,await anchor(file,start,end))
      signal.throwIfAborted()
      const result=repo?{local:[],partial:false}:await searchDocuments(context,commit,query,path,language,limit,signal)
      signal.throwIfAborted()
      let external:unknown=null
      if(context.search){
        try{external=await context.search(query,signal,repo)??null}
        catch(error){
          signal.throwIfAborted()
          if(['FORBIDDEN','STALE'].includes(error instanceof Error?error.message:String(error)))throw error
          result.partial=true
          external={error:'跨仓检索未完成'}
        }
      }
      signal.throwIfAborted()
      await verify(load,await anchor(file,start,end))
      signal.throwIfAborted()
      const output={...result,external}
      // Keep both sources if possible within the ACP client response budget.
      if(JSON.stringify(external).length>10600){
        output.external={error:'请缩小跨仓检索范围'}
        output.partial=true
      }
      while(output.local.length&&JSON.stringify(output).length>11900){
        output.local.pop()
        output.partial=true
      }
      return output
    }
    if(crossActions.includes(action)){
      if(!context.cross)return invalid
      const target=action==='source.relate'&&typeof args.handle==='string'?inspected.get(args.handle):undefined
      const fromSelection={path:file.name,start,end,text:file.md.slice(from,to).slice(0,600)}
      if(!await confirm({args,from:fromSelection,to:target}))return denied
      await verify(load,await anchor(file,start,end))
      signal.throwIfAborted()
      const output=await context.cross(action,args,signal)
      signal.throwIfAborted()
      if(action==='source.inspect'&&output&&typeof output==='object'&&'handle' in output&&
        typeof output.handle==='string'&&'text' in output&&typeof output.text==='string'){
        inspected.set(output.handle,{...args,text:output.text.slice(0,600)})
      }
      if(action==='source.relate'&&typeof args.handle==='string')inspected.delete(args.handle)
      return output
    }
    if(action==='source.list'||action==='source.links'){
      const {path='',offset=0,limit=40}=args
      if(!only(args,['path','offset','limit'])||typeof path!=='string'||!(offset===0||valid(offset))||!valid(limit)||limit>100)return invalid
      if(!await confirm({path,offset,limit}))return denied
      await verify(load,await anchor(file,start,end))
      signal.throwIfAborted()
      const rows=action==='source.list'?paths.filter(p=>p.startsWith(path)):
        (await links(scope,undefined,signal)).filter(r=>r.from.path===(path||file.name)||r.to.path===(path||file.name))
          .map(({id,kind,origin,from,to,provider,created})=>({id,kind,origin,from,to,provider,created}))
      signal.throwIfAborted()
      const items=[]
      let size=0
      for(const row of rows.slice(offset,offset+limit)){
        size+=JSON.stringify(row).length+1
        if(size>10000)break
        items.push(row)
      }
      if(!items.length&&offset<rows.length)return {error:'记录过长'}
      return {commit,items,next_offset:offset+items.length<rows.length?offset+items.length:null}
    }
    if(action==='source.read'){
      const {path,start,end}=args
      if(!only(args,['path','start','end'])||typeof path!=='string'||!paths.includes(path)||
        !valid(start)||!valid(end)||end<start||end-start>=200)return invalid
      if(!await confirm({path,start,end}))return denied
      const target=await load(path)
      if(target.name!==path)throw Error('STALE')
      const span=await anchor(target,start,end)
      signal.throwIfAborted()
      const text=extract(target,start,end)
      if(JSON.stringify(text).length>9000)return {error:'请缩小行号范围'}
      const handle='span-'+(++nextHandle)
      issued.set(handle,{span,text})
      return {commit,handle,span,text}
    }
    const {kind,handle}=args
    if(action!=='source.link'||!only(args,['handle','kind'])||typeof handle!=='string'||
      (kind!=='引用'&&kind!=='关联'))return invalid
    const destination=issued.get(handle)
    if(!destination)return invalid
    const a=await anchor(file,start,end),b=destination.span
    if(a.path===b.path&&a.start===b.start&&a.end===b.end)return invalid
    if(!await confirm({kind,from:{path:file.name,start,end,text:file.md.slice(from,to).slice(0,600)},
      to:{path:b.path,start:b.start,end:b.end,text:destination.text.slice(0,600)}}))return denied
    await verify(load,a)
    signal.throwIfAborted()
    await verify(load,b)
    signal.throwIfAborted()
    const saved=await saveAgentLink(scope,kind,a,b,provider,signal,{from,to})
    issued.delete(handle)
    return {commit,...saved}
  }
}
