import {workspaceBrowser} from '@/api/workspaceBrowser'
import {loadBuildLinks} from './atlasBuild'
import type {Service} from './contracts'

export type AtlasLink={
  source:string;sourceCommit:string;from:string;line:number;sourceLastLine?:number;text:string
  target:string;targetCommit:string;to:string;endLine:number;targetLastLine?:number;targetText:string
  kind:'gn-external'|'call'|'interface'|'docs'|'doccode'|'reference'
  relation?:string;status:'candidate'|'verified';resource:string;count:number
}
export type AtlasRepository={
  repo:string;commit:string;branch?:string;files:string[];fileCount?:number;web?:string;url?:string;includeDirs?:string[]
}
export type AtlasSnapshot={
  texts?:Record<string,string>
  hierarchy?:import("../pages/architecture/hierarchy").Hierarchy[]
  architecture?:import('../pages/architecture/model').Fact[]
  release:string;repositories:AtlasRepository[];links:AtlasLink[];warnings:string[];pending?:boolean
}
type Pin={workspace?:string;repository?:string;name:string;branch:string;commit:string;url?:string|null}
type Options={mapFocus?:string;architecture?:{repo:string;commit:string};service?:Service;workspace?:string;release?:string;signal?:AbortSignal;pins?:readonly Pin[]}
type FileOptions=Options & {repo:string;commit:string;path:string;branch?:string;url?:string|null;repository?:string}
type Endpoint={repo:string;commit:string;path:string;start:number;end:number;excerpt:string}
type Evidence={from:Endpoint;to:Endpoint;kind:string;stream:'docs'|'code';status:AtlasLink['status'];claim:string}
type BrowserPage=Omit<AtlasSnapshot,'links'> & {links?:AtlasLink[];items:Evidence[];next:number|null;batches:string[]}
type Reply=AtlasSnapshot & {body?:string}
type Port={invoke:(name:string,args:object)=>Promise<unknown>}
const port=()=> (window as Window&{__TAURI_INTERNALS__?:Port}).__TAURI_INTERNALS__
const invalid=():never=>{throw Error('BAD_FRAME')}
const browser=()=>workspaceBrowser&&!port()

async function post<T>(action:'evidence'|'source'|'local',args:object,signal?:AbortSignal):Promise<T>{
  if(!browser())throw Error('UNAVAILABLE')
  const response=await fetch('/__triai/'+action,{method:'POST',credentials:'same-origin',redirect:'error',
    cache:'no-store',signal,headers:{'Content-Type':'application/json','x-triai-dev':'1'},body:JSON.stringify(args)})
  const data=await response.json()
  if(!response.ok||data.error)throw Error(data.error||'UNAVAILABLE')
  return data.result
}

const documentPath=(p:string)=>/\.(md|mdx|markdown|mdown|rst)$/i.test(p)
export function projectEvidence({from:a,to:b,kind,stream,claim,status}:Evidence):AtlasLink{
  const label:Record<string,string>={type:'类型引用',include:'头文件引用',protocol:'协议',layout:'内存布局',
    ffi:'外部接口',ipc:'进程通信',call:'调用位置与声明',条款实现:'对应实现'}
  return {source:a.repo,from:a.path,line:a.start,sourceLastLine:a.end,text:a.excerpt,sourceCommit:a.commit,
    target:b.repo,to:b.path,endLine:b.start,targetLastLine:b.end,targetText:b.excerpt,targetCommit:b.commit,
    status,count:1,relation:label[kind]??kind,resource:(label[kind]??kind)+' · '+claim,
    kind:stream==='docs'?(documentPath(a.path)&&documentPath(b.path)?'docs':'doccode'):kind==='call'?'call':'interface'}
}

async function discover(options:Options,file?:FileOptions):Promise<Reply>{
  const {pins,signal}=options
  const request=options.architecture
  if(request&&(file||pins?.length!==1||pins[0].name!==request.repo||pins[0].commit!==request.commit||!oid(request.commit)))invalid()
  const scope=request?{architectureRepo:request.repo,architectureCommit:request.commit}:{}
  const point=file?{repo:file.repo,commit:file.commit,path:file.path,branch:file.branch,url:file.url}:{}
  const native=port()
  signal?.throwIfAborted()
  if(native){
    const data=await native.invoke('triai_atlas',{...scope,...point,pins:pins?.map(({name,branch,commit})=>({name,branch,commit}))})
    signal?.throwIfAborted()
    return data as Reply
  }
  const args={op:'atlas',mapFocus:options.mapFocus,...scope,pins:pins?.map(({name,commit,branch,url})=>({name,commit,branch,url})),...point}
  const first=await post<BrowserPage>('evidence',args,signal)
  let page=first,offset=0
  const links:AtlasLink[]=[]
  for(;;){
    if(!Array.isArray(page.items)||page.release!==first.release||page.links!==undefined&&!Array.isArray(page.links))invalid()
    for(const link of page.links??[])links.push(link)
    // Markdown hyperlinks have their own reader and are not semantic links.
    for(const row of page.items)if(row.kind!=='章节引用')links.push(projectEvidence(row))
    if(page.next===null)break
    if(!Number.isSafeInteger(page.next)||page.next<=offset)invalid()
    offset=page.next
    page=await post<BrowserPage>('evidence',{...args,offset,release:first.release,batches:first.batches},signal)
  }
  return {architecture:first.architecture,hierarchy:first.hierarchy,texts:first.texts,release:first.release,repositories:first.repositories,links,pending:first.pending,warnings:first.warnings}
}

const oid=(s:string)=>typeof s==='string'&&/^(?:[a-f0-9]{40}|[a-f0-9]{64})$/.test(s)
const safe=(p:string)=>typeof p==='string'&&!/[\\\p{Cc}]/u.test(p)&&p.split('/').every(v=>v&&v!=='.'&&v!=='..')
const positive=(n:number)=>Number.isSafeInteger(n)&&n>0
const here=(e:AtlasLink,f:FileOptions)=>
  e.source===f.repo&&e.sourceCommit===f.commit&&e.from===f.path||
  e.target===f.repo&&e.targetCommit===f.commit&&e.to===f.path

async function load(options:Options,file?:FileOptions):Promise<AtlasSnapshot>{
  const {signal,pins}=options
  const data=await discover(options,file)
  if(!data?.release||!Array.isArray(data.repositories)||!Array.isArray(data.links)||!Array.isArray(data.warnings))invalid()
  const allowed=new Map<string,(commit:string,path:string)=>boolean>()
  const grants=data.repositories.map(({repo,commit,branch,files,includeDirs})=>{
    if(!repo||allowed.has(repo)||!oid(commit)||(!file&&!Array.isArray(files))||
      pins&&!pins.some(p=>p.name===repo&&p.commit===commit&&(!branch||p.branch===branch)))invalid()
    const paths=files&&new Set(files)
    allowed.set(repo,(id,path)=>id===commit&&safe(path)&&
      (file&&includeDirs!==undefined?!includeDirs.length||includeDirs.some(dir=>path.startsWith(dir+'/')):!!paths?.has(path)))
    return {name:repo,commit,branch:branch??'',files:file&&includeDirs!==undefined?undefined:files,includeDirs}
  })
  if(file&&!allowed.get(file.repo)?.(file.commit,file.path))throw Error('FORBIDDEN')
  const links:AtlasLink[]=[],seen=new Set<string>()
  const built=await loadBuildLinks(grants,signal,file&&{name:file.repo,path:file.path,commit:file.commit})
  const warnings=[...data.warnings]
  const local:AtlasLink[]=[]
  if(!file&&pins&&typeof indexedDB!=='undefined'){
    const {localAtlas}=await import('./atlasLocal')
    const result=await localAtlas(pins,(repo,commit,path)=>!!allowed.get(repo)?.(commit,path),readAtlasFile,signal)
    if(result.skipped)warnings.push('部分本地关联暂时无法核对')
    for(const e of result.edges)local.push(e)
  }
  for(const e of [...data.links,...built,...local]){
    if(!allowed.get(e.source)?.(e.sourceCommit,e.from)||!allowed.get(e.target)?.(e.targetCommit,e.to)||
      !positive(e.line)||!positive(e.endLine)||!positive(e.count)||!e.text?.trim()||!e.targetText?.trim()||
      e.sourceLastLine!==undefined&&(!positive(e.sourceLastLine)||e.sourceLastLine<e.line)||
      e.targetLastLine!==undefined&&(!positive(e.targetLastLine)||e.targetLastLine<e.endLine)||
      !['gn-external','docs','doccode','interface','call','reference'].includes(e.kind)||
      !['candidate','verified'].includes(e.status)||typeof e.resource!=='string'||(e.relation!=null&&typeof e.relation!=='string'))invalid()
    if(file&&!here(e,file))continue
    const key=JSON.stringify([e.source,e.from,e.line,e.target,e.to,e.endLine,e.kind,e.resource,e.status])
    if(!seen.has(key)){seen.add(key);links.push(e)}
  }
  signal?.throwIfAborted()
  const repositories=data.repositories.map(r=>{
    const pin=pins?.find(p=>p.name===r.repo&&p.commit===r.commit&&(!r.branch||r.branch===p.branch))
    return r.web||!pin?.url?r:{...r,web:pin.url}
  })
  const result:AtlasSnapshot={release:data.release,repositories,links,warnings,pending:data.pending}
  if(options.architecture){
    const {repo,commit}=options.architecture
    const grant=repositories.find(r=>r.repo===repo&&r.commit===commit)
    if(!grant)throw Error('FORBIDDEN')
    const {validateSnapshot}=await import('../pages/architecture/knowledge')
    function project({architecture,hierarchy,texts={}}:Pick<AtlasSnapshot,'architecture'|'hierarchy'|'texts'>){
      const prefix=repo+'/'+commit+'/'
      for(const [key,text] of Object.entries(texts)){
        if(!key.startsWith(prefix)||!allowed.get(repo)?.(commit,key.slice(prefix.length))||typeof text!=='string')invalid()
      }
      validateSnapshot({...result,links:[],texts,architecture,hierarchy})
      return {architecture,hierarchy,texts}
    }
    Object.assign(result,project(data))
    // An imported package may provide evidence only within the live reader's
    // grant. Never import its repository list, permissions, links or release.
    if(!result.architecture?.length&&typeof indexedDB!=='undefined'){
      try{
        const {matchingArchitecture}=await import('../pages/architecture/atlasShelf')
        const cached=await matchingArchitecture(repo,commit,grant.files,signal)
        if(cached)Object.assign(result,project({...cached,texts:{...result.texts,...cached.texts}}))
      }catch{
        warnings.push('未能核对本地架构资料，已使用当前仓库数据')
      }
    }
    signal?.throwIfAborted()
  }
  return result
}

export function loadAtlasData(options:Options={}):Promise<AtlasSnapshot>{
  return load(options)
}
export async function loadAtlasLinks(file:FileOptions){
  const result=await load(file,file)
  if(result.pending&&file.signal&&!file.signal.aborted){
    const timer=window.setTimeout(()=>{
      file.signal?.removeEventListener('abort',cancel)
      if(!file.signal?.aborted)window.dispatchEvent(new Event('triai:atlas-ready'))
    },12000)
    function cancel(){window.clearTimeout(timer)}
    file.signal.addEventListener('abort',cancel,{once:true})
  }
  return result.links
}

export async function readAtlasFile(file:FileOptions):Promise<string>{
  const {repo,commit,path,branch,signal}=file
  if(!oid(commit)||!safe(path))invalid()
  const native=port()
  let url=file.url
  if(native){
    const result=await discover(file,file)
    if(!result.repositories.some(r=>r.repo===repo&&r.commit===commit)||typeof result.body!=='string')throw Error('UNAVAILABLE')
    return result.body
  }
  if(!url){
    const repos=await post<Array<{name:string;url?:string;branches:Pin[]}>>('local',{},signal)
    const selected=repos.filter(r=>r.name===repo&&r.branches.some(b=>b.commit===commit&&(!branch||b.name===branch)))
    if(selected.length!==1)throw Error('AMBIGUOUS')
    url=selected[0].url
  }
  const value=await post<{commit:string;path:string;body:string;image?:string}>('source',
    {name:repo,commit,path,url,branch,preview:true},signal)
  if(value.path!==path||value.commit!==commit||typeof value.body!=='string'||value.image)invalid()
  return value.body
}
