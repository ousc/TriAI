import {afterEach,expect,test,vi} from 'vitest'
import {setupPicker,type SetupSelection} from './setup'

const head={name:'main',commit:'a'.repeat(40)}
const repo={name:'代码库',branches:[head]}

function install(){
  const pick=vi.fn<()=>Promise<unknown>>().mockResolvedValue(repo)
  const clear=vi.fn<()=>Promise<unknown>>().mockResolvedValue(true)
  vi.stubGlobal('triAISetup',Object.freeze({pick,clear}))
  return {pick,clear,picker:setupPicker()!}
}
afterEach(()=>{vi.unstubAllGlobals()})

test('no fallback from an existing read or management binding',()=>{
  expect(setupPicker()).toBeUndefined()
  vi.stubGlobal('triAISetup',{pick:vi.fn()})
  expect(setupPicker()).toBeUndefined()
  const {picker,pick}=install()
  expect(picker).toBeDefined()
  vi.stubGlobal('triAIRepositories',{})
  expect(setupPicker()).toBeUndefined()
  expect(pick).not.toHaveBeenCalled()
})

test('the picker preserves activation, sends no paths and clear requires a positive receipt',async()=>{
  const {picker,pick,clear}=install()
  expect(pick).not.toHaveBeenCalled()
  expect(clear).not.toHaveBeenCalled()
  await expect(Reflect.apply(picker.pick,null,['/tmp'])).rejects.toThrow('BAD_FRAME')
  await expect(Reflect.apply(picker.clear,null,['/tmp'])).rejects.toThrow('BAD_FRAME')
  expect(pick).not.toHaveBeenCalled()
  expect(clear).not.toHaveBeenCalled()
  pick.mockResolvedValueOnce(null)
  const pending=picker.pick()
  expect(pick.mock.calls).toEqual([[]])
  await expect(pending).resolves.toBeNull()
  await expect(picker.pick()).resolves.toEqual(repo)
  clear.mockResolvedValueOnce({ok:true})
  await expect(picker.clear()).rejects.toThrow('BAD_FRAME')
  await expect(picker.clear()).resolves.toBeUndefined()
  expect(clear.mock.calls).toEqual([[],[]])
})

test('valid branch order uses UTF-8, not locale or UTF-16; metadata is detached',async()=>{
  const {picker,pick}=install()
  const commit='b'.repeat(64)
  const branches=['feature/兑换','\ue000','𐀀'].map(name=>({name,commit}))
  pick.mockResolvedValueOnce({name:'镜像',branches})
  const result=await picker.pick()
  expect(result).toEqual({name:'镜像',branches})
  branches[0].name='replacement'
  expect(result?.branches[0].name).toBe('feature/兑换')
  const refs=Array.from({length:512},(_,i)=>({...head,name:'release/'+String(i).padStart(3,'0')}))
  pick.mockResolvedValueOnce({name:'蜜'.repeat(85),branches:refs})
  expect((await picker.pick())?.branches).toHaveLength(512)
})

test('only bounded repository metadata and sorted, unique branch tips cross the boundary',async()=>{
  const {picker,pick}=install()
  for(const invalid of [
    undefined,false,{}, {...repo,path:'/private/root'},
    ...['','..','/repo','x\\repo','C:repo',' repo','x\n','a\u202eb','\ud800','蜜'.repeat(86)].map(name=>({...repo,name})),
    ...['','refs/heads/main','-option','HEAD','@','a..b','x/.dir','x//y','x/.','a.lock',
      'a\u0000','a\u2066b','a\u200bb','a\\b','蜜'.repeat(86),'a/'.repeat(32)+'b'].map(name=>({...repo,branches:[{...head,name}]})),
    ...['0'.repeat(40),'a'.repeat(39),'A'.repeat(40),'g'.repeat(64),'a'.repeat(65)].map(commit=>({...repo,branches:[{...head,commit}]})),
    {...repo,branches:[head,{name:'other',commit:'b'.repeat(64)}]},
    ...[[],[null],[head,head],[head,{...head,name:'a'}],[{...head,path:'/tmp'}],
      Array.from({length:513},(_,i)=>({...head,name:String(i).padStart(3,'0')}))].map(branches=>({...repo,branches})),
  ]){
    pick.mockResolvedValueOnce(invalid)
    await expect(picker.pick()).rejects.toThrow('BAD_FRAME')
  }
})

test('concurrent callers share a single native dialog',async()=>{
  const {picker,pick,clear}=install()
  let finish!:()=>void
  pick.mockImplementationOnce(()=>new Promise(resolve=>{finish=()=>resolve(null)}))
  const pending=picker.pick()
  await expect(setupPicker()!.pick()).rejects.toThrow('BUSY')
  await expect(picker.clear()).rejects.toThrow('BUSY')
  expect(pick).toHaveBeenCalledOnce()
  expect(clear).not.toHaveBeenCalled()
  finish()
  await expect(pending).resolves.toBeNull()
  await expect(picker.clear()).resolves.toBeUndefined()
})

test.each(['pagehide','replacement','reader'])('a late selection cannot survive %s',async cause=>{
  const {picker,pick}=install()
  let finish!:()=>void
  pick.mockImplementationOnce(()=>new Promise(resolve=>{finish=()=>resolve(repo)}))
  const pending=picker.pick()
  if(cause==='pagehide')window.dispatchEvent(new Event('pagehide'))
  if(cause==='replacement')install()
  if(cause==='reader'){
    vi.stubGlobal('triAI',{protocol:0})
    expect(setupPicker()).toBeUndefined()
  }
  finish()
  await expect(pending).rejects.toThrow('FORBIDDEN')
  await expect(picker.pick()).rejects.toThrow('FORBIDDEN')
  expect(pick).toHaveBeenCalledOnce()
})

test('native errors are bounded and never expose filesystem details',async()=>{
  const {picker,pick}=install()
  for(const code of ['BAD_REPOSITORY','DUPLICATE','LIMIT','BUSY']){
    pick.mockRejectedValueOnce(new Error(code))
    await expect(picker.pick()).rejects.toThrow(code)
  }
  pick.mockRejectedValueOnce(new Error('failure opening /private/example/.git'))
  await expect(picker.pick()).rejects.toThrow(/^UNAVAILABLE$/)
})

const selection={branch:head.name,commit:head.commit}
const second={branch:'release/v2',commit:'b'.repeat(64)}
const savedRoot={name:repo.name,...selection}
const stored={repositories:[savedRoot]}
const paired={repositories:[savedRoot,{name:'依赖',...second}]}
function profiles(build?:()=>Promise<unknown>,open?:()=>Promise<unknown>){
  const pick=vi.fn<()=>Promise<unknown>>().mockResolvedValue(repo)
  const clear=vi.fn<()=>Promise<unknown>>().mockResolvedValue(true)
  const saved=vi.fn<()=>Promise<unknown>>().mockResolvedValue(null)
  const save=vi.fn<(rows:readonly SetupSelection[])=>Promise<unknown>>().mockResolvedValue(stored)
  vi.stubGlobal('triAISetup',Object.freeze({pick,clear,save,saved,...(build?{build}:{}),...(open?{open}:{})}))
  return {picker:setupPicker()!,pick,clear,save,saved}
}

function restored(){
  const open=vi.fn<()=>Promise<unknown>>().mockResolvedValue(true)
  const profile=profiles(undefined,open)
  profile.saved.mockResolvedValue(paired)
  return {...profile,open}
}

test('opening requires profile support and cannot coexist with build authority',()=>{
  expect(profiles().picker.open).toBeUndefined()
  expect(builder().picker.open).toBeUndefined()
  expect(restored().picker.build).toBeUndefined()
  const {picker}=profiles(async()=>counts,async()=>true)
  expect(picker.open).toBeUndefined()
  expect(picker.build).toBeUndefined()
  vi.stubGlobal('triAISetup',{pick:vi.fn(),clear:vi.fn(),open:vi.fn(),save:vi.fn()})
  expect(setupPicker()?.open).toBeUndefined()
})

test('only a restored profile permits a one-shot open with no arguments on the original gesture',async()=>{
  const {picker,saved,open}=restored()
  await expect(picker.open!()).rejects.toThrow('STALE')
  await picker.pick()
  await picker.save!([selection])
  await expect(picker.open!()).rejects.toThrow('STALE')
  saved.mockResolvedValueOnce(null)
  await picker.saved!()
  await expect(picker.open!()).rejects.toThrow('STALE')
  await picker.saved!()
  await expect(Reflect.apply(picker.open!,null,[{release:'other'}])).rejects.toThrow('BAD_FRAME')
  expect(open).not.toHaveBeenCalled()
  const pending=picker.open!()
  expect(open.mock.calls).toEqual([[]])
  await expect(pending).resolves.toBeUndefined()
  await expect(picker.open!()).rejects.toThrow('FORBIDDEN')
  await expect(picker.clear()).rejects.toThrow('FORBIDDEN')
  expect(open).toHaveBeenCalledOnce()
})

test('open needs another read after stale publication, unverified refresh or clear',async()=>{
  const {picker,open,saved}=restored()
  await picker.saved!()
  open.mockRejectedValueOnce(new Error('STALE'))
  await expect(picker.open!()).rejects.toThrow('STALE')
  await expect(picker.open!()).rejects.toThrow('STALE')
  await picker.saved!()
  saved.mockResolvedValueOnce({repositories:[]})
  await expect(picker.saved!()).rejects.toThrow('BAD_FRAME')
  await expect(picker.open!()).rejects.toThrow('STALE')
  await picker.saved!()
  await picker.clear()
  await expect(picker.open!()).rejects.toThrow('STALE')
  expect(open).toHaveBeenCalledOnce()
})

test('open requires literal true and redacts host failures on retry',async()=>{
  const {picker,open}=restored()
  await picker.saved!()
  for(const value of [null,false,1,'true',{ok:true},{files:2,spans:2}]){
    open.mockResolvedValueOnce(value)
    await expect(picker.open!()).rejects.toThrow('BAD_FRAME')
  }
  open.mockRejectedValueOnce(new Error('failure reading /private/store'))
  await expect(picker.open!()).rejects.toThrow(/^UNAVAILABLE$/)
  await expect(picker.open!()).resolves.toBeUndefined()
})

test.each(['pagehide','replacement','reader'])('open holds the setup lock and rejects a late acknowledgement after %s',async cause=>{
  const {picker,open,clear,saved}=restored()
  const read=picker.saved!()
  await expect(picker.open!()).rejects.toThrow('BUSY')
  await read
  let finish!:()=>void
  open.mockImplementationOnce(()=>new Promise(resolve=>{finish=()=>resolve(true)}))
  const pending=picker.open!()
  await expect(setupPicker()!.open!()).rejects.toThrow('BUSY')
  await expect(picker.clear()).rejects.toThrow('BUSY')
  await expect(picker.saved!()).rejects.toThrow('BUSY')
  expect(saved).toHaveBeenCalledOnce()
  expect(clear).not.toHaveBeenCalled()
  expect(open).toHaveBeenCalledOnce()
  if(cause==='pagehide')window.dispatchEvent(new Event('pagehide'))
  if(cause==='replacement')install()
  if(cause==='reader')vi.stubGlobal('triAI',{protocol:1})
  finish()
  await expect(pending).rejects.toThrow('FORBIDDEN')
  await expect(picker.saved!()).rejects.toThrow('FORBIDDEN')
})

const counts={files:2,spans:3}
function builder(){
  const build=vi.fn<()=>Promise<unknown>>().mockResolvedValue(counts)
  return {...profiles(build),build}
}

test('build is optional and requires both profile operations',()=>{
  expect(profiles().picker.build).toBeUndefined()
  vi.stubGlobal('triAISetup',{pick:vi.fn(),clear:vi.fn(),saved:vi.fn(),build:vi.fn()})
  expect(setupPicker()?.build).toBeUndefined()
})

test('only a verified saved profile enables a synchronous zero-argument build',async()=>{
  const {picker,save,build}=builder()
  await expect(picker.build!()).rejects.toThrow('STALE')
  await picker.pick()
  save.mockResolvedValueOnce(paired)
  await expect(picker.save!([selection])).rejects.toThrow('BAD_FRAME')
  await expect(picker.build!()).rejects.toThrow('STALE')
  await picker.save!([selection])
  await expect(Reflect.apply(picker.build!,null,[{program:'/tmp'}])).rejects.toThrow('BAD_FRAME')
  expect(build).not.toHaveBeenCalled()
  const request=picker.build!()
  expect(build.mock.calls).toEqual([[]])
  await expect(request).resolves.toEqual(counts)
  await picker.clear()
  await expect(picker.build!()).rejects.toThrow('STALE')
  expect(build).toHaveBeenCalledOnce()
})

test('stale, missing or unreadable profiles require another positive receipt',async()=>{
  const {picker,saved,build,clear}=builder()
  saved.mockResolvedValue(paired)
  await picker.saved!()
  build.mockRejectedValueOnce(new Error('STALE'))
  await expect(picker.build!()).rejects.toThrow('STALE')
  await expect(picker.build!()).rejects.toThrow('STALE')
  await picker.saved!()
  clear.mockResolvedValueOnce(false)
  await expect(picker.clear()).rejects.toThrow('BAD_FRAME')
  await expect(picker.build!()).rejects.toThrow('STALE')
  await picker.saved!()
  saved.mockResolvedValueOnce({repositories:[]})
  await expect(picker.saved!()).rejects.toThrow('BAD_FRAME')
  await expect(picker.build!()).rejects.toThrow('STALE')
  await picker.saved!()
  saved.mockResolvedValueOnce(null)
  await expect(picker.saved!()).resolves.toBeNull()
  await expect(picker.build!()).rejects.toThrow('STALE')
  expect(build).toHaveBeenCalledOnce()
  await picker.saved!()
  await expect(picker.build!()).resolves.toEqual(counts)
})

test('build accepts only two nonnegative safe counts and redacts unexpected failures',async()=>{
  const {picker,saved,build}=builder()
  saved.mockResolvedValueOnce(stored)
  await picker.saved!()
  for(const value of [
    null,true,{files:1},{...counts,path:'/private/root'},
    ...[-1,0.5,Number.MAX_SAFE_INTEGER+1,NaN,Infinity,'2',null].flatMap(n=>[{...counts,files:n},{...counts,spans:n}]),
  ]){
    build.mockResolvedValueOnce(value)
    await expect(picker.build!()).rejects.toThrow(/^BAD_FRAME$/)
  }
  for(const code of ['LIMIT','DUPLICATE','BAD_REPOSITORY','/private/root']){
    build.mockRejectedValueOnce(new Error(code))
    await expect(picker.build!()).rejects.toThrow(/^UNAVAILABLE$/)
  }
  const receipt={files:0,spans:Number.MAX_SAFE_INTEGER}
  build.mockResolvedValueOnce(receipt)
  const answer=await picker.build!()
  expect(answer).toEqual(receipt)
  expect(answer).not.toBe(receipt)
})

test('a profile read before pagehide cannot launch a build on return',async()=>{
  const {picker,saved,build}=builder()
  saved.mockResolvedValueOnce(stored)
  await picker.saved!()
  window.dispatchEvent(new Event('pagehide'))
  await expect(picker.build!()).rejects.toThrow('FORBIDDEN')
  expect(build).not.toHaveBeenCalled()
})

test.each(['pagehide','replacement','reader'])('an in-flight build excludes other operations and discards counts on %s',async cause=>{
  const {picker,saved,build,clear}=builder()
  saved.mockResolvedValueOnce(paired)
  const read=picker.saved!()
  await expect(picker.build!()).rejects.toThrow('BUSY')
  await read
  let finish!:()=>void
  build.mockImplementationOnce(()=>new Promise(resolve=>{finish=()=>resolve(counts)}))
  const request=picker.build!()
  await expect(setupPicker()!.build!()).rejects.toThrow('BUSY')
  await expect(picker.clear()).rejects.toThrow('BUSY')
  await expect(picker.saved!()).rejects.toThrow('BUSY')
  expect(build).toHaveBeenCalledOnce()
  expect(clear).not.toHaveBeenCalled()
  expect(saved).toHaveBeenCalledOnce()
  if(cause==='pagehide')window.dispatchEvent(new Event('pagehide'))
  if(cause==='replacement')install()
  if(cause==='reader')vi.stubGlobal('triAI',{protocol:1})
  finish()
  await expect(request).rejects.toThrow('FORBIDDEN')
  await expect(picker.build!()).rejects.toThrow('FORBIDDEN')
})

test('batch imports and saved profiles retain all 1000 validated entries in order',async()=>{
  const pickMany=vi.fn().mockResolvedValueOnce([repo,null]).mockResolvedValueOnce([repo])
  const remote=Array.from({length:999},(_,i)=>({...repo,name:'lib'+i}))
  const urls=remote.map(({name})=>'https://host/org/'+name+'.git')
  const importGit=vi.fn().mockResolvedValueOnce(remote.slice(1)).mockResolvedValueOnce(remote)
  const receipt={repositories:[repo,...remote].map(({name})=>({name,...selection}))}
  const save=vi.fn().mockResolvedValue(receipt)
  vi.stubGlobal('triAISetup',{pick:vi.fn(),clear:vi.fn(),save,saved:vi.fn().mockResolvedValue(receipt),pickMany,importGit})
  const picker=setupPicker()!
  await expect(picker.pickMany!()).rejects.toThrow('BAD_FRAME')
  await expect(picker.pickMany!()).resolves.toEqual([repo])
  await expect(picker.importGit!(urls)).rejects.toThrow('BAD_FRAME')
  await expect(picker.importGit!(urls)).resolves.toEqual(remote)
  await expect(picker.save!(receipt.repositories.map(()=>selection))).resolves.toEqual(receipt)
  await expect(picker.saved!()).resolves.toEqual(receipt)
  await expect(picker.pickMany!()).rejects.toThrow('STALE')
  expect(pickMany).toHaveBeenCalledTimes(2)
  expect(importGit).toHaveBeenCalledTimes(2)
})

test('remote imports reject credentials, unsafe paths, duplicates and grant replacement',async()=>{
  const importGit=vi.fn()
  const bridge={pick:vi.fn(),clear:vi.fn(),importGit}
  vi.stubGlobal('triAISetup',bridge)
  const picker=setupPicker()!
  for(const url of ['file:///app','https://user:token@host/path','ssh://git@host:0/lib',
    'https://host/a/../b','git@host:-config','https://host/org/lib?token=abc']){
    await expect(picker.importGit!([url])).rejects.toThrow('BAD_REPOSITORY')
  }
  await expect(picker.importGit!(['git@host:lib','git@host:lib'])).rejects.toThrow('DUPLICATE')
  bridge.importGit=vi.fn()
  await expect(picker.importGit!(['git@host:lib'])).rejects.toThrow('FORBIDDEN')
  expect(importGit).not.toHaveBeenCalled()
  expect(bridge.importGit).not.toHaveBeenCalled()
})

test('saving is offered only with the matching profile reader',()=>{
  for(const method of ['save','saved']){
    vi.stubGlobal('triAISetup',{pick:vi.fn(),clear:vi.fn(),[method]:vi.fn()})
    expect(setupPicker()?.save).toBeUndefined()
    expect(setupPicker()?.saved).toBeUndefined()
  }
})

test('save sends only the selected root and dependency tips, in order, on the same user gesture',async()=>{
  const {picker,pick,save}=profiles()
  await picker.pick()
  pick.mockResolvedValueOnce({name:'依赖',branches:[{name:second.branch,commit:second.commit}]})
  await picker.pick()
  await expect(picker.save!([second,selection])).rejects.toThrow('STALE')
  await expect(picker.save!([selection])).rejects.toThrow('STALE')
  await expect(picker.save!([{...selection,commit:'c'.repeat(40)},second])).rejects.toThrow('STALE')
  const path={...selection,path:'/private/root'}
  await expect(picker.save!([path,second])).rejects.toThrow('BAD_FRAME')
  expect(save).not.toHaveBeenCalled()
  save.mockResolvedValueOnce(paired)
  const input=[{...selection},second]
  const pending=picker.save!(input)
  input[0].branch='changed'
  expect(save.mock.calls).toEqual([[[selection,second]]])
  await expect(pending).resolves.toEqual(paired)
  await expect(picker.pick()).rejects.toThrow('STALE')
  await expect(picker.save!([selection,second])).rejects.toThrow('STALE')
  expect(save).toHaveBeenCalledOnce()
  await picker.clear()
  await expect(picker.save!([selection])).rejects.toThrow('STALE')
  await picker.pick()
  await expect(picker.save!([selection])).resolves.toEqual(stored)
})

test('restoration reads only a redacted summary and a failed clear leaves it locked',async()=>{
  const {picker,saved,pick,save,clear}=profiles()
  saved.mockResolvedValueOnce(paired)
  const read=picker.saved!()
  const again=setupPicker()!.saved!()
  expect(saved.mock.calls).toEqual([[]])
  expect(await read).toEqual(paired)
  expect(await again).toEqual(paired)
  clear.mockResolvedValueOnce(false)
  await expect(picker.clear()).rejects.toThrow('BAD_FRAME')
  await expect(picker.pick()).rejects.toThrow('STALE')
  expect(pick).not.toHaveBeenCalled()
  expect(save).not.toHaveBeenCalled()
  await picker.clear()
  await expect(picker.saved!()).resolves.toBeNull()
  expect(saved).toHaveBeenCalledTimes(2)
})

test('malformed summaries and unexpected receipt identities are rejected',async()=>{
  const {picker,saved,save}=profiles()
  for(const invalid of [
    {schema:'triai-selection/1',...stored},{repositories:[]},{repositories:[savedRoot,savedRoot,null]},
    ...[{path:'/private/root'},{inode:'1'},{device:'1'},{name:'x/y'},{branch:'refs/heads/main'},
      {commit:'0'.repeat(40)},{commit:'C'.repeat(40)}].map(patch=>({repositories:[{...savedRoot,...patch}]})),
  ]){
    saved.mockResolvedValueOnce(invalid)
    await expect(picker.saved!()).rejects.toThrow('BAD_FRAME')
  }
  await picker.pick()
  for(const receipt of [null,paired,...[{name:'other'},{branch:'other'},{commit:'d'.repeat(40)}]
    .map(patch=>({repositories:[{...savedRoot,...patch}]}))]){
    save.mockResolvedValueOnce(receipt)
    await expect(picker.save!([selection])).rejects.toThrow('BAD_FRAME')
  }
  save.mockRejectedValueOnce(new Error('STALE'))
  await expect(picker.save!([selection])).rejects.toThrow('STALE')
  saved.mockResolvedValueOnce(paired)
  await expect(picker.saved!()).resolves.toEqual(paired)
})

test.each(['save','saved'])('a late %s cannot disclose a receipt after the picker is retired',async operation=>{
  const {picker,saved,save,clear}=profiles()
  let finish!:()=>void
  const deferred=new Promise(resolve=>{finish=()=>resolve(stored)})
  if(operation==='save'){
    await picker.pick()
    save.mockReturnValueOnce(deferred)
  }else saved.mockReturnValueOnce(deferred)
  const request=operation==='save'?picker.save!([selection]):picker.saved!()
  await expect(picker.clear()).rejects.toThrow('BUSY')
  expect(clear).not.toHaveBeenCalled()
  window.dispatchEvent(new Event('pagehide'))
  finish()
  await expect(request).rejects.toThrow('FORBIDDEN')
  await expect(picker.saved!()).rejects.toThrow('FORBIDDEN')
})

test('native scope is pinned to the selected branch and checked against the returned receipt',async()=>{
  const row={branch:head.name,commit:head.commit,includeDirs:['llvm','lldb']}
  const expected={repositories:[{name:repo.name,...row}]}
  const save=vi.fn().mockResolvedValueOnce({repositories:[{name:repo.name,branch:head.name,commit:head.commit}]}).mockResolvedValueOnce(expected)
  vi.stubGlobal('triAISetup',Object.freeze({pick:async()=>repo,clear:async()=>true,save,saved:async()=>expected}))
  const picker=setupPicker()!
  await picker.pick()
  await expect(picker.save!([{...row,includeDirs:['.git']}])).rejects.toThrow('BAD_FRAME')
  await expect(picker.save!([row])).rejects.toThrow('BAD_FRAME')
  expect(await picker.save!([row])).toEqual(expected)
  expect(await picker.saved!()).toEqual(expected)
  expect(save).toHaveBeenCalledWith([row])
})
