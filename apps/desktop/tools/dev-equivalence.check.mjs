// Real merge, revert and restoration. Each route gets a private cache root,
// with an independently built target as the reference for the two warm paths.
import {test} from 'node:test'
import assert from 'node:assert/strict'
import {execFile} from 'node:child_process'
import {promisify} from 'node:util'
import {mkdir,mkdtemp,realpath,rename,rm,writeFile} from 'node:fs/promises'
import {tmpdir} from 'node:os'
import {join} from 'node:path'
import {chooseBaseline,evolution,historyGraph,treeDiff} from './dev-history.mjs'
import {buildNavigation,loadNavigation} from './dev-navigation.mjs'
import {usages} from './dev-usages.mjs'
import {ffiLinks} from './dev-ffi.mjs'
import {ipcLinks} from './dev-ipc.mjs'

const run=promisify(execFile)
const env=Object.fromEntries(Object.entries(process.env).filter(([key])=>!key.startsWith('GIT_')))
async function git(cwd,...args){
 const {stdout}=await run('git',['-c','core.hooksPath=/dev/null','-c','core.autocrlf=false',
  '-c','user.email=test@example.invalid','-c','user.name=Test','-c','commit.gpgsign=false',
  '-c','rerere.enabled=false',...args],{cwd,encoding:'buffer',
   env:{...env,GIT_CONFIG_NOSYSTEM:'1',GIT_CONFIG_GLOBAL:'/dev/null',GIT_NO_REPLACE_OBJECTS:'1'}})
 return stdout
}

async function fixture(t){
 const root=await realpath(await mkdtemp(join(tmpdir(),'triai-equivalence-')))
 t.after(()=>rm(root,{recursive:true,force:true}))
 const repo=join(root,'repo')
 await mkdir(repo)
 const cmd=(...args)=>git(repo,...args)
 const head=async()=>(await cmd('rev-parse','HEAD')).toString().trim()
 const save=async subject=>{
  await cmd('add','-A')
  await cmd('commit','-qm',subject)
  return head()
 }
 const put=(path,text)=>writeFile(join(repo,path),text+'\n')
 await cmd('init','-q')
 await cmd('checkout','-qb','base-line')
 await put('consumer.cj','foreign func transfer(n: Int64): UInt8')
 await put('transfer.c','#include <stdint.h>\nuint8_t transfer(int64_t n) { return 0; }')
 await put('client.ts','ipcRenderer.invoke("open", id);\nlookUp();')
 await put('bridge.js','ipcMain.handle("open", fn);')
 await put('queue.cj','class Queue {\n func enqueue() { add() }\n func add() {}\n}')
 await put('legacy.ts','export function retired() {}')
 const base=await save('shared start')
 // A changes the consumer path. B changes the producer without touching the consumer.
 await cmd('checkout','-qb','move')
 await rename(join(repo,'client.ts'),join(repo,'view.ts'))
 await rm(join(repo,'legacy.ts'))
 const A=await save('rename consumer and remove obsolete definition')
 await cmd('checkout','-qb','contract',base)
 await put('transfer.c','#include <stdint.h>\nuint8_t transfer(int32_t n) { return 0; }')
 await put('bridge.js','ipcMain.on("open", fn);')
 await put('queue.cj','class Queue {\n func enqueue() { add() }\n}\nclass Other { func add() {} }')
 await put('definitions.ts','export function lookUp() {}')
 const B=await save('change ABI and IPC, introduce a declaration')
 await cmd('checkout','-qb','combined',A)
 await cmd('merge','--no-ff','-qm','combine',B)
 const C=await head()
 await cmd('revert','--no-edit',B)
 const D=await head()
 await cmd('revert','--no-edit',D)
 const E=await head()
 // Leave an unrelated dirty checkout. No route may read its contents.
 await put('view.ts','incorrectWorkingTree();')
 const refs=[{name:'move',commit:A},{name:'contract',commit:B},{name:'combined',commit:E}]
 const graph=await historyGraph({repo,git,commit:E,refs})
 return {root,repo,graph,base,A,B,C,D,E}
}

async function inventory(repo,commit){
 const tree=await git(repo,'ls-tree','-rz',commit)
 return new Map(tree.toString().split('\0').filter(Boolean).map(row=>{
  const [header,path]=row.split('\t')
  return [path,header.split(' ')[2]]
 }))
}

async function observe(nav,commit,blobs){
 const client=nav.has('view.ts')?'view.ts':'client.ts'
 const ffi=[...ffiLinks(nav.get('consumer.cj'),nav.get('transfer.c'))]
 const ipc=[...ipcLinks(nav.get(client),nav.get('bridge.js'))]
 const query=symbol=>usages({symbol,commit,blobs,loadIndex:async()=>null,loadNavigation:async()=>nav,
  git:async()=>assert.fail('navigation must answer without reading a checkout')})
 const {reused,...coverage}=nav.summary
 return {rows:[...nav],postings:[...nav.postings],coverage,ffi,ipc,
  lookup:await query('lookUp'),removed:await query('retired')}
}

async function route(ctx,name,commits){
 const {root,repo,graph,A,B,D}=ctx
 const snapshots=[]
 const inventories=new Map()
 let result
 for(const commit of commits){
  const dir=join(root,name,commit)
  const blobs=await inventory(repo,commit)
  const baseline=await chooseBaseline({graph,target:commit,snapshots})
  if(snapshots.length){
   assert.ok(snapshots.includes(baseline.commit))
   const replay=new Map(inventories.get(baseline.commit))
   for(const {path,oldOid,newOid} of baseline.diff.files){
    assert.equal(replay.get(path)??null,oldOid)
    if(newOid)replay.set(path,newOid)
    else replay.delete(path)
   }
   assert.deepEqual(replay,blobs)
  }else assert.equal(baseline,undefined)
  const index=await buildNavigation({repo,commit,dir,git,baseline:baseline&&{...baseline,dir:join(root,name,baseline.commit)}})
  if(baseline)assert.equal(index.baseline,baseline.commit)
  if(!snapshots.length)assert.equal(index.summary.reused,0)
  else assert.ok(index.summary.reused>0,'warm route did not use any existing blobs')
  const nav=await loadNavigation({dir,commit,blobs})
  result=await observe(nav,commit,blobs)
  assert.deepEqual(result,await observe(index,commit,blobs))
  const compatible=commit===A||commit===D
  const call=nav.get('queue.cj').plan.rows.find(row=>row.head.name==='enqueue').calls[0]
  assert.equal(call.symbol,'add')
  assert.equal(call.target?.line,compatible?3:undefined)
  const client=commit===B?'client.ts':'view.ts'
  for(const links of [result.ffi,result.ipc]){
   assert.equal(links.length,compatible?1:0)
   if(compatible){
    assert.equal(links[0].evidence,'candidate')
    assert.equal(links[0].direction,'outgoing')
   }
  }
  assert.equal(nav.has('client.ts'),commit===B)
  assert.equal(nav.has('view.ts'),commit!==B)
  assert.ok(!nav.postings.has('incorrectWorkingTree'))
  assert.deepEqual(result.removed.items.map(row=>row.path),commit===B?['legacy.ts']:[])
  assert.deepEqual(result.lookup.items.filter(row=>row.kind==='call').map(row=>row.path),[client])
  assert.deepEqual(result.lookup.items.filter(row=>row.kind==='declaration').map(row=>row.path),
   compatible?[]:['definitions.ts'])
  snapshots.push(commit)
  inventories.set(commit,blobs)
 }
 return result
}

test('fork/merge navigation, reverse transitions and reverted edges agree with isolated rebuilds',async t=>{
 const ctx=await fixture(t)
 const {graph,base,A,B,C,D,E}=ctx
 const node=commit=>graph.nodes.find(n=>n.commit===commit)
 assert.deepEqual(node(C).parents,[A,B])
 assert.deepEqual(node(A).parents,[base])
 assert.deepEqual(node(B).parents,[base])
 assert.equal(node(C).tree,node(E).tree)
 assert.equal(node(A).tree,node(D).tree)
 const forward=await treeDiff({graph,from:A,to:B})
 const reverse=await treeDiff({graph,from:B,to:A})
 assert.deepEqual(reverse.files.map(f=>[f.path,f.oldOid,f.newOid]),
  forward.files.map(f=>[f.path,f.newOid,f.oldOid]))
 assert.equal(forward.files.find(f=>f.path==='view.ts').oldOid,forward.files.find(f=>f.path==='client.ts').newOid)
 const branchHistory=await evolution({graph,from:A,to:B})
 assert.deepEqual(new Set(branchHistory.edges.map(e=>e.side)),new Set(['from','to']))
 assert.deepEqual((await treeDiff({graph,from:C,to:E})).files,[])
 const best=await chooseBaseline({graph,target:E,snapshots:[A,B,C]})
 assert.equal(best.commit,C)
 assert.equal(best.cost,0)
 for(const path of ['transfer.c','bridge.js','definitions.ts']){
  const edges=(await evolution({graph,from:C,to:E,path})).edges
  assert.deepEqual(edges.map(e=>[e.from,e.to]),[[C,D],[D,E]])
  assert.equal(edges[0].files[0].newOid,edges[1].files[0].oldOid)
  assert.equal(edges[0].files[0].oldOid,edges[1].files[0].newOid)
 }
 for(const [name,start,via,end] of [['merge',A,B,C],['reverse',C,B,A],['restored',C,D,E]]){
  await t.test(name,async()=>{
   const cold=await route(ctx,name+'-cold',[end])
   assert.deepEqual(await route(ctx,name+'-direct',[start,end]),cold)
   assert.deepEqual(await route(ctx,name+'-via',[start,via,end]),cold)
  })
 }
})
