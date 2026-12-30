import {directoryFields,sameDirectories,type DirectoryScope} from './directoryScope'
import {validBranch} from '../pages/repositories/sync'

export type SetupRepository={name:string;branches:readonly {name:string;commit:string}[]}
const buildMessages=new Map<string,string>([
  ['NO_SOURCES','当前提交没有可收录的源文件。纯 Markdown 仓库请先在设置中授权文档条款核对。'],
  ['INVALID_SOURCES','请检查源码路径、编码、数量和大小'],['OFFLINE','服务离线'],
  ['BAD_PROFILE','仓库配置无效'],['NO_GRANT','请先允许 TriAI 读取这个仓库'],['OVERLAP','请分别选择仓库，避免一个目录包含另一个'],
  ['STORE_INSIDE_REPOSITORY','索引目录位于仓库内'],['ARGUMENTS','构建参数无效'],
  ['GRAMMAR','无法加载语法分析器'],['BUILD','索引没建好，请重试'],['INVALID_INVENTORY','仓库清单无效'],
  ['STORE_PATH','索引路径无效'],['STORE_MODEL','这份索引与当前版本不兼容，请重建索引'],['STORE_CHANGED','索引目录已变化'],
  ['STORE_EXISTS','索引已存在'],['STORE_INIT','索引初始化失败'],['STORE_OBJECTS','索引数据不完整，请重建索引'],
  ['STORE_OPEN','无法打开索引'],['STORE_PACKAGE','索引包无效'],['STORE_PARENT','请检查索引目录是否存在、能否写入'],
  ['STORE_POLICY','当前设置无法用于这份索引，请检查索引设置'],['STORE_PUBLISH','索引发布失败'],['STORE_STAGE','无法保存临时索引，请检查磁盘空间和写入权限'],
  ['STORE_SYNC','索引同步失败'],['STORE_TARGET','索引目标无效'],['STORE_WRITE','无法写入索引，请检查磁盘空间和目录权限'],
  ['REVOKED','仓库授权已撤销'],['BUSY','还有索引任务在运行，请稍后重试'],['BOOTSTRAP_TIMEOUT','首次构建用时过长，请稍后重试'],
  ['BOOTSTRAP_LAUNCH','无法启动构建服务'],['BOOTSTRAP_EXIT','构建服务异常退出'],
])
export function buildProblem(error:unknown){
  return buildMessages.get(error instanceof Error?error.message:typeof error==='string'?error:'')??'索引没建好，请重试'
}
const gitPart=(value:string)=>/^[A-Za-z0-9_][A-Za-z0-9._-]{0,254}$/.test(value)&&!value.endsWith('.')
export function gitAddress(url:string){
  if(!url||url.length>1024||/[^!-~]/.test(url))return false
  const regular=/^(?:https:\/\/|ssh:\/\/(?:([A-Za-z0-9._-]{1,64})@)?)([A-Za-z0-9.-]{1,253})(?::([1-9][0-9]{0,4}))?\/(.+)$/.exec(url)
  const short=/^git@([A-Za-z0-9.-]{1,253}):(.+)$/.exec(url)
  if(!regular&&!short)return false
  if(regular&&((regular[1]&&!gitPart(regular[1]))||Number(regular[3])>65535))return false
  const host=regular?.[2]??short![1]
  const parts=(regular?.[4]??short![2]).split('/')
  return host.split('.').every(label=>label.length<=63&&gitPart(label)&&!label.endsWith('-')&&!label.includes('_'))&&
    parts.every(gitPart)&&gitPart(parts[parts.length-1].replace(/\.git$/,''))
}
export type SetupSelection=DirectoryScope&{branch:string;commit:string}
export type SavedSetup={repositories:readonly (SetupSelection & {name:string})[]}
type SetupIssue='installation'|'selection'
export type SetupPicker={
  readonly issue?:SetupIssue
  readonly publishedOnly?:true
  readonly requiresFreshSelection?:boolean
  readonly managedBuild?:true
  pick:()=>Promise<SetupRepository|null>
  pickMany?:()=>Promise<SetupRepository[]|null>
  scan?:()=>Promise<SetupRepository[]|null>
  importGit?:(urls:string[],pin?:SetupSelection)=>Promise<SetupRepository[]|null>
  clear:()=>Promise<void>
  save?:(selections:readonly SetupSelection[])=>Promise<SavedSetup>
  saved?:()=>Promise<SavedSetup|null>
  build?:()=>Promise<{files:number;spans:number}>
  buildApi?:()=>Promise<{files:number;spans:number}>
  open?:()=>Promise<void>
}
type Bridge={
  readonly issue?:never
  readonly publishedOnly?:true
  readonly requiresFreshSelection?:boolean
  readonly managedBuild?:true
  pick?:()=>Promise<unknown>
  pickMany?:()=>Promise<unknown>
  scan?:()=>Promise<unknown>
  importGit?:(urls:string[],pin?:SetupSelection)=>Promise<unknown>
  clear?:()=>Promise<unknown>
  save?:(selections:readonly SetupSelection[])=>Promise<unknown>
  saved?:()=>Promise<unknown>
  build?:()=>Promise<unknown>
  buildApi?:()=>Promise<unknown>
  open?:()=>Promise<unknown>
}
const pickers=new WeakMap<Bridge,SetupPicker>()
const deny=async():Promise<never>=>{throw new Error('FORBIDDEN')}
const utf8=new TextEncoder()

function exact(value:unknown,keys:string[]):value is Record<string,unknown>{
  return !!value&&typeof value==='object'&&!Array.isArray(value)&&
    Object.keys(value).length===keys.length&&keys.every(key=>Object.hasOwn(value,key))
}

function label(value:unknown):value is string{
  return typeof value==='string'&&value.length>0&&value.length<=255&&value.trim()===value&&
    !/[\p{Cc}\p{Cs}\u061c\u200b-\u200f\u2028-\u202e\u2060-\u206f\ufeff]/u.test(value)&&utf8.encode(value).length<=255
}
const basename=(value:unknown):value is string=>label(value)&&value!=='.'&&value!=='..'&&!/[\\/:]/.test(value)
const branch=(value:unknown):value is string=>label(value)&&validBranch(value)&&value.split('/').length<=32
const commit=(value:unknown):value is string=>typeof value==='string'&&
  /^(?:[0-9a-f]{40}|[0-9a-f]{64})$/.test(value)&&!/^0+$/.test(value)

// Git ref order is bytewise. JS UTF-16 order differs for supplementary characters.
function before(a:Uint8Array,b:Uint8Array){
  for(let i=0;i<Math.min(a.length,b.length);i++)if(a[i]!==b[i])return a[i]<b[i]
  return a.length<b.length
}

function repository(value:unknown):SetupRepository|null{
  if(value===null)return null
  if(!exact(value,['name','branches'])||!basename(value.name)||
    !Array.isArray(value.branches)||!value.branches.length||value.branches.length>512)
    throw new Error('BAD_FRAME')
  const branches:{name:string;commit:string}[]=[]
  let previous:Uint8Array|undefined
  for(const row of value.branches){
    if(!exact(row,['name','commit'])||!branch(row.name)||!commit(row.commit)||
      (branches.length>0&&row.commit.length!==branches[0].commit.length))
      throw new Error('BAD_FRAME')
    const bytes=utf8.encode(row.name)
    if(previous&&!before(previous,bytes))throw new Error('BAD_FRAME')
    previous=bytes
    branches.push({name:row.name,commit:row.commit})
  }
  return {name:value.name,branches}
}

function summary(value:unknown):SavedSetup{
  if(!exact(value,['repositories'])||!Array.isArray(value.repositories)||
    value.repositories.length<1)throw new Error('BAD_FRAME')
  const repositories=[]
  for(const row of value.repositories){
    if(!(exact(row,['name','branch','commit'])||exact(row,['name','branch','commit','includeDirs']))||!basename(row.name)||!branch(row.branch)||!commit(row.commit))
      throw new Error('BAD_FRAME')
    repositories.push(Object.freeze({name:row.name,branch:row.branch,commit:row.commit,...directoryFields(row.includeDirs)}))
  }
  return Object.freeze({repositories:Object.freeze(repositories)})
}

// Native code rechecks the actual roots and refs. This copy checks that the
// UI chose a previously displayed tip in the correct slot, without a path.
function selected(value:unknown,picked:readonly SetupRepository[]):SetupSelection[]{
  if(!Array.isArray(value)||value.length<1)throw new Error('BAD_FRAME')
  if(value.length!==picked.length)throw new Error('STALE')
  const rows:SetupSelection[]=[]
  for(const row of value){
    if(!(exact(row,['branch','commit'])||exact(row,['branch','commit','includeDirs']))||!branch(row.branch)||!commit(row.commit))throw new Error('BAD_FRAME')
    if(!picked[rows.length].branches.some(tip=>tip.name===row.branch&&tip.commit===row.commit))
      throw new Error('STALE')
    rows.push({branch:row.branch,commit:row.commit,...directoryFields(row.includeDirs)})
  }
  return rows
}

// The native launcher alone decides whether the unconfigured main window
// gets this capability. A disconnected reader is never a setup grant.
function current(){
  if(typeof window==='undefined'||window.top!==window||'triAI' in window||'triAIRepositories' in window)return
  return (window as Window & {triAISetup?:Bridge|{readonly issue:SetupIssue}}).triAISetup
}

type PublishedRepository=SavedSetup['repositories'][number]
type ExtensionBridge=Bridge & {
  published:()=>Promise<unknown>
  rebuild:()=>Promise<unknown>
  scope?:(index:number,row:PublishedRepository,includeDirs:string[])=>Promise<unknown>
  remove:(index:number,row:PublishedRepository)=>Promise<unknown>
}

function extension(){
  if(typeof window==='undefined'||window.top!==window)return
  const host=window as Window & {triAI?:{desktopStore?:boolean};triAIExtension?:ExtensionBridge}
  if(host.triAI?.desktopStore===true)return host.triAIExtension
}

export async function publishedSelection():Promise<SavedSetup>{
  const host=extension()
  if(!host||typeof host.published!=='function')throw new Error('FORBIDDEN')
  const data=await host.published()
  if(host!==extension())throw new Error('FORBIDDEN')
  return summary(data)
}

function counts(value:unknown){
  if(!exact(value,['files','spans']))throw new Error('BAD_FRAME')
  const {files,spans}=value
  if(typeof files!=='number'||!Number.isSafeInteger(files)||files<0||
    typeof spans!=='number'||!Number.isSafeInteger(spans)||spans<0)throw new Error('BAD_FRAME')
  return {files,spans}
}

export async function rebuildPublished():Promise<{files:number;spans:number}>{
  const host=extension()
  if(!host||typeof host.rebuild!=='function')throw new Error('FORBIDDEN')
  const result=await host.rebuild()
  if(host!==extension())throw new Error('FORBIDDEN')
  return counts(result)
}

export function canChangeDirectories(){return typeof extension()?.scope==='function'}
export async function changeDirectories(index:number,row:PublishedRepository,dirs:string[]){
  const host=extension()
  if(!host||typeof host.scope!=='function')throw Error('FORBIDDEN')
  if(!Number.isSafeInteger(index)||index<0)throw Error('BAD_FRAME')
  const selected=summary({repositories:[row]}).repositories[0]
  const result=await host.scope(index,selected,directoryFields(dirs).includeDirs??[])
  if(host!==extension())throw Error('FORBIDDEN')
  return counts(result)
}

export async function removeRepository(index:number,row:PublishedRepository):Promise<{files:number;spans:number}>{
  const host=extension()
  if(!host||typeof host.remove!=='function')throw new Error('FORBIDDEN')
  if(!Number.isSafeInteger(index)||index<0)throw new Error('BAD_FRAME')
  const selected=summary({repositories:[row]}).repositories[0]
  const result=await host.remove(index,selected)
  if(host!==extension())throw new Error('FORBIDDEN')
  return counts(result)
}

export function extensionPicker():SetupPicker|undefined {
  return pickerFor(extension)
}

export function setupPicker():SetupPicker|undefined {
  return pickerFor(current)
}

function pickerFor(readBridge:typeof current):SetupPicker|undefined {
  const bridge=readBridge()
  if(!bridge||typeof bridge!=='object')return
  if('issue' in bridge){
    const {issue}=bridge
    if(!exact(bridge,['issue'])||(issue!=='installation'&&issue!=='selection'))return
    // The host granted no commands. Never delegate a call from this picker.
    return Object.freeze<SetupPicker>({issue,pick:deny,clear:deny})
  }
  const {pick,pickMany,scan,importGit,clear,save,saved,build,buildApi,open,requiresFreshSelection,managedBuild,publishedOnly}=bridge
  if((scan!==undefined&&typeof scan!=='function')||(pickMany!==undefined&&typeof pickMany!=='function')||(importGit!==undefined&&typeof importGit!=='function'))return
  if('publishedOnly' in bridge){
    if(publishedOnly!==true||!exact(bridge,['publishedOnly','saved'])||typeof saved!=='function')return
  }else if(typeof pick!=='function'||typeof clear!=='function')return
  const existing=pickers.get(bridge)
  if(existing)return existing
  if(requiresFreshSelection!==undefined&&typeof requiresFreshSelection!=='boolean')return
  const profiles=typeof save==='function'&&typeof saved==='function'
  if(managedBuild!==undefined&&(managedBuild!==true||requiresFreshSelection||!profiles||typeof build!=='function'||open!==undefined))return
  const picked:SetupRepository[]=[]
  let locked=false
  // Saving a new selection permits a build. Reopening a publication needs
  // an explicit read of the host's stored selection.
  let receipt:'saved'|'paired'|'restored'|undefined
  let reading:Promise<SavedSetup|null>|undefined
  let pending=false
  let retired=false
  // Only a launch rejection can mark this receipt as consumed by publication.
  const reopenRequired=new Error('REOPEN_REQUIRED')
  const authorized=()=>!retired&&readBridge()===bridge&&!('issue' in bridge)&&bridge.pick===pick&&bridge.clear===clear&&
    bridge.pickMany===pickMany&&bridge.scan===scan&&bridge.importGit===importGit&&
    bridge.save===save&&bridge.saved===saved&&bridge.build===build&&bridge.buildApi===buildApi&&bridge.open===open&&
    bridge.requiresFreshSelection===requiresFreshSelection&&bridge.managedBuild===managedBuild&&bridge.publishedOnly===publishedOnly
  async function call<T>(method:()=>Promise<unknown>,args:unknown[],decode:(value:unknown)=>T,building=false):Promise<T>{
    if(!authorized())throw new Error('FORBIDDEN')
    if(args.length)throw new Error('BAD_FRAME')
    if(pending)throw new Error('BUSY')
    pending=true
    const hide=()=>{retired=true}
    window.addEventListener('pagehide',hide,{once:true})
    try{
      // Invoke before the first await to preserve the user's activation.
      const result=await method()
      if(!authorized())throw new Error('FORBIDDEN')
      return decode(result)
    }catch(error){
      const code=error instanceof Error?error.message:typeof error==='string'?error:''
      if(!authorized()||code==='FORBIDDEN'||code==='UNAUTHORIZED'){
        retired=true
        throw new Error('FORBIDDEN')
      }
      if(error===reopenRequired){
        retired=true
        receipt=undefined
        throw new Error('REOPEN_REQUIRED')
      }
      if((building&&buildMessages.has(code))||['BUSY','BAD_FRAME','BAD_REPOSITORY','NO_REPOSITORIES','DUPLICATE','LIMIT','STALE'].includes(code))throw new Error(code)
      throw new Error('UNAVAILABLE')
    }finally{
      window.removeEventListener('pagehide',hide)
      pending=false
    }
  }
  if(publishedOnly&&saved){
    const published=Object.freeze<SetupPicker>({
      publishedOnly:true,pick:deny,clear:deny,
      saved:(...args:unknown[])=>{
        if(args.length)return Promise.reject(new Error('BAD_FRAME'))
        reading??=call(()=>saved.call(bridge),args,value=>value===null?null:summary(value))
          .finally(()=>{reading=undefined})
        return reading
      },
    })
    window.addEventListener('pagehide',()=>{retired=true},{once:true})
    pickers.set(bridge,published)
    return published
  }
  if(!pick||!clear)return
  const picker:SetupPicker={
    ...(requiresFreshSelection?{requiresFreshSelection:true}:{}),
    ...(managedBuild?{managedBuild:true}:{}),
    pick:(...args:unknown[])=>call(()=>{
      if(locked)throw new Error('STALE')
      return pick.call(bridge)
    },args,value=>{
      const result=repository(value)
      if(result&&(profiles||pickMany||scan||importGit))picked.push(structuredClone(result))
      return result
    }),
    clear:(...args:unknown[])=>call(()=>{
      receipt=undefined
      return clear.call(bridge)
    },args,value=>{
      if(value!==true)throw new Error('BAD_FRAME')
      picked.length=0
      locked=false
    }),
  }
  function batch(value:unknown,count?:number){
    if(value===null)return null
    if(!Array.isArray(value)||!value.length||
      (count!==undefined&&value.length!==count))throw new Error('BAD_FRAME')
    const rows=Array.from(value,item=>{
      const row=repository(item)
      if(!row)throw new Error('BAD_FRAME')
      return row
    })
    for(const row of structuredClone(rows))picked.push(row)
    return rows
  }
  const localBatch=(method:()=>Promise<unknown>)=>(...args:unknown[])=>call(()=>{
    if(locked)throw new Error('STALE')
    return method.call(bridge)
  },args,batch)
  if(pickMany)picker.pickMany=localBatch(pickMany)
  if(scan)picker.scan=localBatch(scan)
  if(importGit)picker.importGit=(urls,pin,...args:unknown[])=>{
    let count:number
    return call(()=>{
      if(locked)throw new Error('STALE')
      if(!Array.isArray(urls)||!urls.length)throw new Error('BAD_FRAME')
      const values=Array.from(urls)
      if(!values.every(url=>typeof url==='string'&&gitAddress(url)))throw new Error('BAD_REPOSITORY')
      if(new Set(values).size!==values.length)throw new Error('DUPLICATE')
      count=values.length
      if(pin===undefined)return importGit.call(bridge,values)
      if(count!==1||!exact(pin,['branch','commit'])||!branch(pin.branch)||!commit(pin.commit))throw Error('BAD_FRAME')
      return importGit.call(bridge,values,{branch:pin.branch,commit:pin.commit})
    },args,value=>batch(value,count))
  }
  if(profiles){
    picker.save=(selections,...args:unknown[])=>{
      let expected:SetupSelection[]
      return call(()=>{
        if(locked)throw new Error('STALE')
        expected=selected(selections,picked)
        return save.call(bridge,structuredClone(expected))
      },args,value=>{
        const result=summary(value)
        if(result.repositories.length!==expected.length||result.repositories.some((row,i)=>
          row.name!==picked[i].name||row.branch!==expected[i].branch||row.commit!==expected[i].commit||!sameDirectories(row,expected[i])))
          throw new Error('BAD_FRAME')
        locked=true
        receipt=result.repositories.length===2?'paired':'saved'
        picked.length=0
        return result
      })
    }
    picker.saved=(...args:unknown[])=>{
      if(args.length)return Promise.reject(new Error('BAD_FRAME'))
      // A second mount may share the outstanding read, never a completed one.
      if(reading)return reading
      reading=call(()=>{
        receipt=undefined
        return saved.call(bridge)
      },args,value=>{
        if(value===null){
          locked=false
          return null
        }
        const result=summary(value)
        locked=true
        receipt='restored'
        picked.length=0
        return result
      }).finally(()=>{reading=undefined})
      return reading
    }
    function launch<T>(operation:'build'|'buildApi'|'open',method:()=>Promise<unknown>,decode:(value:unknown)=>T){
      window.addEventListener('pagehide',()=>{retired=true},{once:true})
      return (...args:unknown[])=>call(async()=>{
        if(!receipt||(operation==='open'&&receipt!=='restored')||
          (operation==='build'&&requiresFreshSelection&&receipt==='restored')||
          (operation==='buildApi'&&receipt!=='paired'))throw new Error('STALE')
        try{
          const result=await method.call(bridge)
          // Both modes share one receipt. A rejected build may still fall back
          // to the default mode, but a completed build cannot be replayed.
          if(receipt==='paired'&&(requiresFreshSelection||managedBuild)&&typeof buildApi==='function')receipt=undefined
          return result
        }catch(error){
          const code=error instanceof Error?error.message:typeof error==='string'?error:''
          if(code==='REOPEN_REQUIRED')throw reopenRequired
          if(code==='STALE')receipt=undefined
          if(operation!=='open'&&buildMessages.has(code))throw error
          if(['STALE','BUSY','BAD_FRAME','FORBIDDEN','UNAUTHORIZED'].includes(code))throw error
          throw new Error('UNAVAILABLE')
        }
      },args,decode,operation!=='open')
    }
    if(typeof build==='function'&&open===undefined){
      picker.build=launch('build',build,counts)
      if((requiresFreshSelection||managedBuild)&&typeof buildApi==='function')
        picker.buildApi=launch('buildApi',buildApi,counts)
    }else if(typeof open==='function'&&build===undefined){
      picker.open=launch('open',open,value=>{
        if(value!==true)throw new Error('BAD_FRAME')
        receipt=undefined
        retired=true
      })
    }
  }
  pickers.set(bridge,picker)
  return picker
}
