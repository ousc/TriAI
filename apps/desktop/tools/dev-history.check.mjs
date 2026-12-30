import {test} from 'node:test'
import assert from 'node:assert/strict'
import {execFile} from 'node:child_process'
import {promisify} from 'node:util'
import {mkdtemp,rm,writeFile,mkdir} from 'node:fs/promises'
import {join} from 'node:path'
import {tmpdir} from 'node:os'
import {historyGraph,treeDiff,evolution,chooseBaseline} from './dev-history.mjs'

const run=promisify(execFile)
async function git(cwd,...args){
  const env={PATH:process.env.PATH,GIT_CONFIG_GLOBAL:'/dev/null',GIT_CONFIG_NOSYSTEM:'1',GIT_NO_REPLACE_OBJECTS:'1'}
  return (await run('git',['-c','core.hooksPath=/dev/null','-c','user.name=Test',
    '-c','user.email=test@example.invalid','-c','commit.gpgsign=false',...args],{cwd,env,encoding:'buffer'})).stdout
}
async function fixture(t){
  const repo=await mkdtemp(join(tmpdir(),'triai-history-'))
  t.after(()=>rm(repo,{recursive:true,force:true}))
  const cmd=(...args)=>git(repo,...args)
  const head=async()=>(await cmd('rev-parse','HEAD')).toString().trim()
  await cmd('init','-q')
  await cmd('symbolic-ref','HEAD','refs/heads/main')
  await mkdir(join(repo,'src'))
  const path='src/信号\t头.c'
  async function save(file,text,message){
    await writeFile(join(repo,file),text)
    await cmd('add','--',file)
    await cmd('commit','-qm',message)
    return head()
  }
  const root=await save(path,'A','root')
  const changed=await save(path,'B','temporary change')
  const restored=await save(path,'A','restore original')
  await cmd('checkout','-qb','side',restored)
  const side=await save('side.c','SIDE','side')
  await cmd('checkout','-q','main')
  const main=await save('main.c','MAIN','main')
  await cmd('merge','-q','--no-ff','-m','merge side','side')
  const merge=await head()
  await cmd('checkout','-qb','private',root)
  const secret=await save('private.c','private','not authorized')
  const refs=[{name:'main',commit:merge},{name:'side',commit:side}]
  const requests=[]
  const graph=await historyGraph({repo,commit:merge,refs,git:(...args)=>{requests.push(args.slice(1));return git(...args)}})
  return {repo,graph,path,root,changed,restored,side,main,merge,secret,refs,requests,save,cmd}
}

test('the authorized DAG preserves both parents, reverse links and pinned branch labels',async t=>{
  const {graph,merge,main,side,restored,secret,repo,refs,requests}=await fixture(t)
  const nodes=new Map(graph.nodes.map(n=>[n.commit,n]))
  assert.equal(nodes.size,6)
  assert.equal(nodes.has(secret),false)
  assert.deepEqual(nodes.get(merge).parents,[main,side])
  assert.deepEqual(new Set(nodes.get(restored).children),new Set([main,side]))
  assert.deepEqual(nodes.get(side).branches,['side'])
  assert.equal(nodes.get(merge).subject,'merge side')
  assert.ok(requests.every(args=>['log','rev-parse'].includes(args[0])))
  await assert.rejects(historyGraph({repo,git,commit:secret,refs}),/FORBIDDEN/)
  await assert.rejects(treeDiff({graph,from:secret,to:merge}),/FORBIDDEN/)
  await assert.rejects(evolution({graph,from:merge,to:secret}),/FORBIDDEN/)
  await assert.rejects(treeDiff({graph:structuredClone(graph),from:main,to:side}),/FORBIDDEN/)
  await assert.rejects(treeDiff({graph,from:main,to:side,path:'../private.c'}),/BAD_FRAME/)
})

test('branch comparisons invert additions, deletions and blob identities without touching the checkout',async t=>{
  const {graph,main,side,root,changed,path,requests}=await fixture(t)
  const forward=await treeDiff({graph,from:main,to:side})
  const count=requests.length
  const backward=await treeDiff({graph,from:side,to:main})
  assert.equal(requests.length,count)
  assert.deepEqual(forward.files.map(f=>[f.path,f.kind]),[['main.c','deleted'],['side.c','added']])
  assert.deepEqual(backward.files.map(f=>[f.path,f.kind]),[['main.c','added'],['side.c','deleted']])
  assert.equal(forward.files[0].oldOid,backward.files[0].newOid)
  const edit=await treeDiff({graph,from:root,to:changed,path})
  assert.equal(edit.files[0].path,path)
  assert.equal(edit.files[0].kind,'modified')
  assert.equal(edit.files[0].newOid,(await treeDiff({graph,from:changed,to:root,path})).files[0].oldOid)
})

test('evolution preserves restored changes and both merge inputs, including non-first-parent work',async t=>{
  const {graph,root,restored,changed,main,merge,side,path}=await fixture(t)
  assert.deepEqual((await treeDiff({graph,from:root,to:restored})).files,[])
  const result=await evolution({graph,from:root,to:merge,path})
  assert.deepEqual(result.edges.map(e=>[e.from,e.to]),[[root,changed],[changed,restored]])
  const all=await evolution({graph,from:restored,to:merge})
  assert.deepEqual(new Set(all.edges.filter(e=>e.to===merge).map(e=>e.from)),new Set([main,side]))
  assert.ok(all.edges.some(e=>e.from===restored&&e.to===side))
  const forks=await evolution({graph,from:main,to:side})
  assert.deepEqual(new Set(forks.edges.map(e=>e.side)),new Set(['from','to']))
  assert.deepEqual((await evolution({graph,from:merge,to:merge})).edges,[])
})

test('sparse snapshots use changed bytes rather than recency or number of edges',async t=>{
  const {repo,cmd,save,graph,root,restored,changed,secret,merge}=await fixture(t)
  const equal=await chooseBaseline({graph,target:restored,snapshots:[changed,secret,root]})
  assert.equal(equal.commit,root)
  assert.equal(equal.cost,0)
  assert.equal(await chooseBaseline({graph,target:restored,snapshots:[secret]}),undefined)
  await cmd('checkout','-q','main')
  const small=await save('tiny.c','x','tiny')
  const large=await save('big.c','b'.repeat(20000),'big')
  const target=await save('big.c','small','target')
  const full=await historyGraph({repo,git,commit:target,refs:[{name:'main',commit:target}]})
  const best=await chooseBaseline({graph:full,target,snapshots:[merge,small,large]})
  assert.equal(best.commit,small)
  assert.equal(best.cost,6)
  assert.deepEqual(best.diff.files.map(f=>f.path),['big.c'])
})
