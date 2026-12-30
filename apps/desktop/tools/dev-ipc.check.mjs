import {test} from 'node:test'
import assert from 'node:assert/strict'
import {execFile} from 'node:child_process'
import {promisify} from 'node:util'
import {mkdtemp,writeFile,rm} from 'node:fs/promises'
import {join} from 'node:path'
import {tmpdir} from 'node:os'
import {fileURLToPath} from 'node:url'
import {runnerImport} from 'vite'
import {extractIPC,ipcLinks} from './dev-ipc.mjs'

const run=promisify(execFile)
const {module:{sourceTokens}}=await runnerImport(fileURLToPath(new URL('../src/pages/documents/sourceTokens.ts',import.meta.url)))
const index=(path,body)=>({ipc:extractIPC(path,body,[],sourceTokens)})
async function checkout(t,path,source){
 const cwd=await mkdtemp(join(tmpdir(),'triai-ipc-'))
 t.after(()=>rm(cwd,{recursive:true,force:true}))
 async function git(...args){
  const {stdout}=await run('git',['-c','user.name=Source','-c','user.email=source@example.invalid',
   '-c','core.hooksPath=/dev/null','-c','commit.gpgSign=false',...args],
   {cwd,env:{PATH:process.env.PATH,GIT_CONFIG_GLOBAL:'/dev/null',GIT_CONFIG_NOSYSTEM:'1'}})
  return stdout
 }
 async function save(text){
  await writeFile(join(cwd,path),text)
  await git('add','--',path)
  await git('commit','-qm','endpoint')
  return (await git('rev-parse','HEAD')).trim()
 }
 await git('init','-q')
 const commit=await save(source)
 return {commit,save,read:async rev=>index(path,await git('show',rev+':'+path))}
}

const client=`const TOKEN = 'org.example.Clock';
async function read(remote: rpc.IRemoteObject, data: rpc.MessageSequence, reply: rpc.MessageSequence) {
  data.writeInterfaceToken(TOKEN);
  return await remote.sendMessageRequest(17, data, reply, new rpc.MessageOption());
}`
const service=`int ClockStub::OnRemoteRequest(uint32_t code, MessageParcel& data, MessageParcel& reply, MessageOption& opt) {
  if (data.ReadInterfaceToken() != u"org.example.Clock") return -1;
  switch (code) {
    case 0x11: return GetTime(reply);
    default: return -2;
  }
}`

test('two independent repositories: ArkTS proxy and C++ dispatcher at pinned commits',async t=>{
 const a=await checkout(t,'proxy.ets',client)
 const b=await checkout(t,'service.cpp',service)
 const next=await b.save(service.replace('0x11','0x12'))
 const proxy=await a.read(a.commit),stub=await b.read(b.commit)
 assert.deepEqual([...ipcLinks(proxy,stub)],[{kind:'IPC',evidence:'candidate',direction:'outgoing',
  sourceLine:4,line:4,symbol:'OpenHarmony IPC · org.example.Clock #17'}])
 assert.equal([...ipcLinks(stub,proxy)][0].direction,'incoming')
 assert.deepEqual([...ipcLinks(proxy,await b.read(next))],[])
})

test('matching names alone, wrong parcels, dynamic codes and different transports cannot join',()=>{
 const proxy=index('proxy.ets',client),stub=index('service.cpp',service)
 for(const text of [client.replace('data.write','another.write'),client.replace('17,','tx,'),
  client.replace('17,','17+1,'),client.replace('Clock','Other'),client.replace('sendMessageRequest','transact'),
  '/* '+client+' */',"const s='data.writeInterfaceToken(TOKEN); r.sendRequest(17,data,x,y)'"])
  assert.deepEqual([...ipcLinks(index('proxy.ets',text),stub)],[])
 for(const text of [service.replace('switch (code)','switch (other)'),service.replace('data.Read','x.Read'),
  service.replace('!=','='),service.replace('0x11','0x11+1'),service.replace('org.example.Clock','org.example.Calendar')])
  assert.deepEqual([...ipcLinks(proxy,index('stub.cpp',text))],[])
 // A class rename alone leaves both the descriptor and the transaction unchanged.
 const renamed=index('stub.cpp',service.replace('ClockStub','CalendarStub'))
 assert.deepEqual([...ipcLinks(proxy,renamed)],[...ipcLinks(proxy,stub)])
 assert.deepEqual([...ipcLinks(proxy,proxy)],[])
})

test('Unix stream endpoints cross Rust and Go, Electron send and invoke stay separate',()=>{
 const client=index('client.rs','let stream = UnixStream::connect("/run/demo.sock")?;')
 const server=index('server.go','listener, err := net.Listen("unix", "/run/demo.sock")')
 assert.equal([...ipcLinks(client,server)][0].evidence,'candidate')
 assert.deepEqual([...ipcLinks(client,index('server.go','net.Listen("tcp", "/run/demo.sock")'))],[])
 const renderer=index('view.ts','ipcRenderer.invoke("open", id)')
 assert.equal([...ipcLinks(renderer,index('main.js','ipcMain.handle("open", fn)'))].length,1)
 assert.deepEqual([...ipcLinks(renderer,index('main.js','ipcMain.on("open", fn)'))],[])
})
