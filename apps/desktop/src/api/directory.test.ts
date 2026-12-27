import {expect,test,vi} from 'vitest'
import {directoryFrame,directoryReply,type DirectoryFrame} from './directory'
import {repositoryManagement,type RepositoryBridge} from './repositoryManagement'

const scope={workspace:'w',repository:'r',release:'a'}
const root={...scope,path:'',cursor:null}
const commit='a'.repeat(40)
const cursor='b'.repeat(64)
const entry={name:'源码',directory:true}
const page={...scope,path:'',commit,entries:[entry],next:cursor}
const frame=directoryFrame('directory-1',root)
const signal=()=>new AbortController().signal

function setup(){
  const read=new AbortController()
  const socket=new AbortController()
  let revoke!:()=>void
  const directory=vi.fn<NonNullable<RepositoryBridge['directory']>>(async({id})=>({id,result:page}))
  const bridge:RepositoryBridge={
    protocol:1,workspace:'w',generation:'g',repositories:['r'],directory,
    send:vi.fn(),subscribe(fn){revoke=()=>fn('revoked');return vi.fn()},
  }
  const connect=(b:RepositoryBridge)=>repositoryManagement('w','g',read.signal,()=>socket.signal,b)!
  const manager=connect(bridge)
  return {read,socket,bridge,directory,connect,manager,revoke,host:manager.directory!}
}

test('only a single explicitly bound directory port receives listings',async()=>{
  const {bridge,connect,host,directory,manager}=setup()
  expect(connect({...bridge,directory:undefined}).directory).toBeUndefined()
  expect(connect({...bridge,repositories:['r','other']}).directory).toBeUndefined()
  expect(manager.source).toBeUndefined()
  expect(await host.list('a','',null,signal())).toEqual(page)
  const result={...page,path:'源码',entries:[{name:' a %.ets ',directory:false}],next:null}
  directory.mockImplementationOnce(async({id})=>({id,result}))
  const listed=await host.list('a','源码',null,signal())
  expect(listed).toEqual(result)
  result.entries[0].name='overwritten'
  expect(listed.entries[0].name).toBe(' a %.ets ')
  const frames=directory.mock.calls.map(([request])=>request)
  expect(frames.map(f=>f.args)).toEqual([root,{...root,path:'源码'}])
  expect(new Set(frames.map(f=>f.id)).size).toBe(2)
  for(const request of frames){
    expect(request.id).toMatch(/^directory-[1-9][0-9]{0,117}$/)
    expect(request.op).toBe('list_directory')
  }
  expect(bridge.send).not.toHaveBeenCalled()
})

test('byte limits, path segments and opaque cursors are checked before dispatch',async()=>{
  const {host,directory}=setup()
  const max='蜜'.repeat(85)
  const boundary=(max+'/').repeat(16)+'x'
  expect(new TextEncoder().encode(boundary).length).toBe(4097)
  for(const path of ['.','..','/x','x/','x//y','x/../y','./x','C:/x','a\\b','x\u0000','x\u0085',
    '\ud800',max+'x',boundary]){
    await expect(host.list('a',path,null,signal())).rejects.toMatchObject({code:'BAD_QUERY'})
  }
  for(const invalid of ['',cursor.toUpperCase(),cursor.slice(1),'0'.repeat(65)]){
    await expect(host.list('a','',invalid,signal())).rejects.toMatchObject({code:'BAD_CURSOR'})
  }
  expect(directory).not.toHaveBeenCalled()
  const path=(max+'/').repeat(15)+'a/'+max.slice(1)+'xy'
  expect(new TextEncoder().encode(path).length).toBe(4096)
  expect(directoryFrame('directory-'+'1'.repeat(118),{...root,path})).toMatchObject({args:{path}})
  for(const bad of ['directory-0','directory-01','directory-'+'1'.repeat(119),'source-1']){
    expect(()=>directoryFrame(bad,root)).toThrow('BAD_QUERY')
  }
})

test('directory pages reject foreign identities, malformed records, duplicate names and stalled cursors',()=>{
  const decode=(patch:object)=>directoryReply(frame,{id:frame.id,result:{...page,...patch}})
  for(const patch of [
    {workspace:'other'},{repository:'other'},{release:'b'},{path:'other'},{commit:commit.toUpperCase()},
    {commit:'a'.repeat(41)},{next:commit},{next:undefined},{extra:true},{entries:null},
    {entries:[]},{entries:[entry,entry]},{entries:[{...entry,directory:'true'}]},
    {entries:[{...entry,bytes:'data'}]},{entries:Array.from({length:65},(_,i)=>({...entry,name:String(i)}))},
    ...['','.','..','x/y','x\\y','x:','\udfff','\n','蜜'.repeat(86)].map(name=>({entries:[{...entry,name}]})),
  ])expect(()=>decode(patch)).toThrow('BAD_FRAME')
  for(const raw of [null,{id:'other',result:page},{id:frame.id,error:'FORBIDDEN',result:page},
    {id:frame.id,error:'UNKNOWN'},{id:'wrong',error:'FORBIDDEN'}]){
    expect(()=>directoryReply(frame,raw)).toThrow('BAD_FRAME')
  }
  expect(()=>directoryReply({...frame,args:{...root,cursor}},{id:frame.id,result:page})).toThrow('BAD_FRAME')
  expect(decode({entries:[],next:null,commit:'c'.repeat(64)}).entries).toEqual([])
})

test('every page and directory remains bound to one release and commit',async()=>{
  const {host,directory}=setup()
  await host.list('a','',null,signal())
  directory.mockImplementationOnce(async({id})=>({id,result:{...page,next:null,commit:'c'.repeat(40)}}))
  await expect(host.list('a','',cursor,signal())).rejects.toMatchObject({code:'BAD_FRAME'})
  await expect(host.list('b','',null,signal())).rejects.toMatchObject({code:'NO_RELEASE'})
  directory.mockImplementationOnce(async({id,args})=>{
    args.path='spoofed'
    return {id,result:{...page,path:args.path,next:null}}
  })
  await expect(host.list('a','',cursor,signal())).rejects.toMatchObject({code:'BAD_FRAME'})
  directory.mockImplementationOnce(async({id})=>({id,result:{...page,next:null}}))
  expect((await host.list('a','',cursor,signal())).commit).toBe(commit)
  expect(directory).toHaveBeenCalledTimes(4)
})

test('a directory denial retires only that grant and all its pending lists',async()=>{
  const {host,directory,manager,read}=setup()
  directory.mockImplementationOnce(()=>new Promise(()=>{}))
  const pending=host.list('a','',null,signal())
  directory.mockImplementationOnce(async({id})=>({id,error:'FORBIDDEN'}))
  const denied=host.list('a','',null,signal())
  await Promise.all([pending,denied].map(p=>expect(p).rejects.toMatchObject({code:'FORBIDDEN'})))
  expect(host.grant.aborted).toBe(true)
  expect(manager.grant.aborted).toBe(false)
  expect(read.signal.aborted).toBe(false)
  await expect(host.list('a','',null,signal())).rejects.toMatchObject({code:'FORBIDDEN'})
  expect(directory).toHaveBeenCalledTimes(2)
})

test('denied directory requests leave the independent source method usable',async()=>{
  const {bridge,connect,directory}=setup()
  const source=vi.fn<NonNullable<RepositoryBridge['source']>>(async({id,args})=>({
    id,result:{...args,offset:'0',chunk:'Zg=='},
  }))
  const manager=connect({...bridge,source})
  directory.mockImplementationOnce(async({id})=>({id,error:'FORBIDDEN'}))
  await expect(manager.directory!.list('a','',null,signal())).rejects.toMatchObject({code:'FORBIDDEN'})
  const fragment=await manager.source!.read({...scope,honey_id:'h',relation:'R18',member:true,
    rule_version:'triai/1',args:['1','2','3']},signal())
  expect(fragment).toEqual({offset:'0',text:'f'})
  expect(source).toHaveBeenCalledOnce()
  expect(bridge.send).not.toHaveBeenCalled()
})

test.each(['caller','reader','bridge','socket','replace'])('late directory delivery is suppressed on %s',async reason=>{
  const {host,directory,read,revoke,socket,bridge}=setup()
  const caller=new AbortController()
  let finish!:()=>void
  directory.mockImplementationOnce(({id}:DirectoryFrame)=>new Promise(resolve=>{
    finish=()=>resolve({id,result:page})
  }))
  const pending=host.list('a','',null,caller.signal)
  if(reason==='caller')caller.abort()
  if(reason==='reader')read.abort()
  if(reason==='bridge')revoke()
  if(reason==='socket')socket.abort()
  if(reason==='replace')bridge.directory=vi.fn()
  finish()
  await expect(pending).rejects.toMatchObject({
    code:reason==='caller'?'CANCELLED':reason==='socket'?'UNAVAILABLE':'FORBIDDEN',
  })
  expect(host.grant.aborted).toBe(!['caller','socket'].includes(reason))
})
