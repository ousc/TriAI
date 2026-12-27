import {validBranch} from '../pages/repositories/sync'

export type SetupRepository={name:string;branches:readonly {name:string;commit:string}[]}
export type SetupSelection={branch:string;commit:string}
export type SavedSetup={repositories:readonly (SetupSelection & {name:string})[]}
type SetupIssue='installation'|'selection'
export type SetupPicker={
  readonly issue?:SetupIssue
  readonly publishedOnly?:true
  readonly requiresFreshSelection?:boolean
  pick:()=>Promise<SetupRepository|null>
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
  pick?:()=>Promise<unknown>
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
    value.repositories.length<1||value.repositories.length>2)throw new Error('BAD_FRAME')
  const repositories=[]
  for(const row of value.repositories){
    if(!exact(row,['name','branch','commit'])||!basename(row.name)||!branch(row.branch)||!commit(row.commit))
      throw new Error('BAD_FRAME')
    repositories.push(Object.freeze({name:row.name,branch:row.branch,commit:row.commit}))
  }
  return Object.freeze({repositories:Object.freeze(repositories)})
}

// Native code rechecks the actual roots and refs. This copy checks that the
// UI chose a previously displayed tip in the correct slot, without a path.
function selected(value:unknown,picked:readonly SetupRepository[]):SetupSelection[]{
  if(!Array.isArray(value)||value.length<1||value.length>2)throw new Error('BAD_FRAME')
  if(value.length!==picked.length)throw new Error('STALE')
  const rows:SetupSelection[]=[]
  for(const row of value){
    if(!exact(row,['branch','commit'])||!branch(row.branch)||!commit(row.commit))throw new Error('BAD_FRAME')
    if(!picked[rows.length].branches.some(tip=>tip.name===row.branch&&tip.commit===row.commit))
      throw new Error('STALE')
    rows.push({branch:row.branch,commit:row.commit})
  }
  return rows
}

// The native launcher alone decides whether the unconfigured main window
// gets this capability. A disconnected reader is never a setup grant.
function current(){
  if(typeof window==='undefined'||window.top!==window||'triAI' in window||'triAIRepositories' in window)return
  return (window as Window & {triAISetup?:Bridge|{readonly issue:SetupIssue}}).triAISetup
}

export function setupPicker():SetupPicker|undefined {
  const bridge=current()
  if(!bridge||typeof bridge!=='object')return
  if('issue' in bridge){
    const {issue}=bridge
    if(!exact(bridge,['issue'])||(issue!=='installation'&&issue!=='selection'))return
    // The host granted no commands. Never delegate a call from this picker.
    return Object.freeze<SetupPicker>({issue,pick:deny,clear:deny})
  }
  const {pick,clear,save,saved,build,buildApi,open,requiresFreshSelection,publishedOnly}=bridge
  if('publishedOnly' in bridge){
    if(publishedOnly!==true||!exact(bridge,['publishedOnly','saved'])||typeof saved!=='function')return
  }else if(typeof pick!=='function'||typeof clear!=='function')return
  const existing=pickers.get(bridge)
  if(existing)return existing
  if(requiresFreshSelection!==undefined&&typeof requiresFreshSelection!=='boolean')return
  const profiles=typeof save==='function'&&typeof saved==='function'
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
  const authorized=()=>!retired&&current()===bridge&&!('issue' in bridge)&&bridge.pick===pick&&bridge.clear===clear&&
    bridge.save===save&&bridge.saved===saved&&bridge.build===build&&bridge.buildApi===buildApi&&bridge.open===open&&
    bridge.requiresFreshSelection===requiresFreshSelection&&bridge.publishedOnly===publishedOnly
  async function call<T>(method:()=>Promise<unknown>,args:unknown[],decode:(value:unknown)=>T):Promise<T>{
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
      const code=error instanceof Error?error.message:''
      if(!authorized()||code==='FORBIDDEN'||code==='UNAUTHORIZED'){
        retired=true
        throw new Error('FORBIDDEN')
      }
      if(error===reopenRequired){
        retired=true
        receipt=undefined
        throw new Error('REOPEN_REQUIRED')
      }
      if(['BUSY','BAD_FRAME','BAD_REPOSITORY','DUPLICATE','LIMIT','STALE'].includes(code))throw new Error(code)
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
    pick:(...args:unknown[])=>call(()=>{
      if(locked)throw new Error('STALE')
      if(picked.length===2)throw new Error('LIMIT')
      return pick.call(bridge)
    },args,value=>{
      const result=repository(value)
      if(profiles&&result)picked.push(structuredClone(result))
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
          row.name!==picked[i].name||row.branch!==expected[i].branch||row.commit!==expected[i].commit))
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
          if(receipt==='paired'&&requiresFreshSelection&&typeof buildApi==='function')receipt=undefined
          return result
        }catch(error){
          const code=error instanceof Error?error.message:''
          if(code==='REOPEN_REQUIRED')throw reopenRequired
          if(code==='STALE')receipt=undefined
          if(['STALE','BUSY','BAD_FRAME','FORBIDDEN','UNAUTHORIZED'].includes(code))throw error
          throw new Error('UNAVAILABLE')
        }
      },args,decode)
    }
    if(typeof build==='function'&&open===undefined){
      const counts=(value:unknown)=>{
        if(!exact(value,['files','spans']))throw new Error('BAD_FRAME')
        const {files,spans}=value
        if(typeof files!=='number'||!Number.isSafeInteger(files)||files<0||
          typeof spans!=='number'||!Number.isSafeInteger(spans)||spans<0)throw new Error('BAD_FRAME')
        return {files,spans}
      }
      picker.build=launch('build',build,counts)
      if(requiresFreshSelection&&typeof buildApi==='function')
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
