import {test} from 'node:test'
import {architectureExecutable} from './dev-architecture.mjs'
import assert from 'node:assert/strict'
import {mkdtemp,rm,writeFile,mkdir} from 'node:fs/promises'
import {execFileSync} from 'node:child_process'
import {join} from 'node:path'
import {tmpdir} from 'node:os'

test('first-page architecture reads authorized blobs at one revision only',async t=>{
 const home=await mkdtemp(join(tmpdir(),'triai-live-'))
 t.after(()=>rm(home,{recursive:true,force:true}))
 const env={...process.env,HOME:home,GIT_CONFIG_GLOBAL:'/dev/null',GIT_CONFIG_NOSYSTEM:'1'}
 const git=(...args)=>execFileSync('/usr/bin/git',args,{cwd:home,env,encoding:'utf8'}).trim()
 git('init','-q')
 await mkdir(join(home,'lib'))
 await writeFile(join(home,'lib/CMakeLists.txt'),'add_library(engine STATIC render.cpp)\n')
 await writeFile(join(home,'lib/render.cpp'),'void render() {}\n')
 await writeFile(join(home,'README.md'),'unavailable\n')
 git('add','.')
 git('-c','user.name=Test','-c','user.email=test@example.invalid','commit','-qm','snapshot')
 const commit=git('rev-parse','HEAD')
 await writeFile(join(home,'lib/CMakeLists.txt'),'not part of the snapshot')
 const repo='demo',branch='main'
 const context={local:new Map([[repo,{repo:home,item:{name:repo,branches:[{name:branch,commit}],includeDirs:['lib']}}]])}
 const prev=process.env.HOME
 process.env.HOME=home
 const {atlas}=await import('./dev-atlas.mjs')
 process.env.HOME=prev
 const args={pins:[{name:repo,branch,commit}],architectureRepo:repo,architectureCommit:commit}
 const data=await atlas(context,args)
 assert.equal(data.texts[repo+'/'+commit+'/lib/CMakeLists.txt'],'add_library(engine STATIC render.cpp)\n')
 assert.equal(data.texts[repo+'/'+commit+'/README.md'],undefined)
 if(await architectureExecutable()){
   const next=await atlas(context,args)
   assert.deepEqual(next.architecture,data.architecture)
   assert.ok(data.architecture.some(f=>f.kind==='component'&&f.object==='engine'))
   assert.equal(data.hierarchy[0].commit,commit)
 }else{
   assert.equal(data.architecture,undefined)
   assert.equal(data.incomplete,true)
 }
 const saved=process.env.TRIAI_ARCHITECTURE_BIN
 try{
  process.env.TRIAI_ARCHITECTURE_BIN=join(home,'missing')
  const fallback=await atlas(context,args)
  assert.equal(fallback.incomplete,true)
  assert.equal(fallback.architecture,undefined)
  assert.equal(fallback.texts[repo+'/'+commit+'/lib/CMakeLists.txt'],'add_library(engine STATIC render.cpp)\n')
 }finally{
  if(saved===undefined)delete process.env.TRIAI_ARCHITECTURE_BIN
  else process.env.TRIAI_ARCHITECTURE_BIN=saved
 }
 assert.equal((await atlas(context,{})).texts,undefined)
 await assert.rejects(atlas(context,{...args,architectureCommit:'a'.repeat(40)}),/FORBIDDEN/)
 await assert.rejects(atlas(context,{...args,architectureRepo:'other'}),/FORBIDDEN/)
 await assert.rejects(atlas(context,{...args,repo,commit,path:'lib/render.cpp'}),/FORBIDDEN/)
})
