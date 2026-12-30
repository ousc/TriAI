import test from 'node:test'
import assert from 'node:assert/strict'
import {execFile} from 'node:child_process'
import {promisify} from 'node:util'
import {mkdtemp,writeFile,rm,mkdir,realpath} from 'node:fs/promises'
import {join} from 'node:path'
import {tmpdir} from 'node:os'
import {openBatch,produce} from './dev-production.mjs'
const run=promisify(execFile)
test('batch replay binds both ends and keeps older publications queryable',async t=>{
 const root=await realpath(await mkdtemp(join(tmpdir(),'triai-evidence-')))
 t.after(()=>rm(root,{recursive:true,force:true}))
 async function commit(repo,path,body){
  const cwd=join(root,repo)
  await mkdir(cwd,{recursive:true})
  const git=async(...args)=>(await run('/usr/bin/git',args,{cwd})).stdout.trim()
  await git('init','-q','--template=')
  await writeFile(join(cwd,path),body)
  await git('add',path)
  await git('-c','user.name=test','-c','user.email=test@example.invalid','-c','commit.gpgsign=false','commit','-qm','source')
  return {cwd,repo,commit:await git('rev-parse','HEAD')}
 }
 const consumer=await commit('consumer','a.cpp','#include <demo/option.h>\n')
 const lib=join(root,'lib','include','demo')
 await mkdir(lib,{recursive:true})
 const first=await commit('lib','include/demo/option.h','#pragma once\n')
 const pins=[consumer,first]
 const batch=await produce(root,pins,'code')
 assert.equal(batch.total,1)
 const next=await commit('consumer','a.cpp','// #include <demo/option.h>\n')
 assert.equal((await produce(root,[next,first],'code')).total,0)
 const old=openBatch(root,pins,'code')
 try{
  const hit=old.query({repo:'consumer',path:'a.cpp',line:1}).items[0]
  assert.equal(hit.status,'candidate')
  assert.equal(hit.to.commit,first.commit)
  assert.equal(hit.from.commit,consumer.commit)
  assert.equal(hit.to.excerpt,'#pragma once')
  assert.equal(old.query({repo:'lib',path:'include/demo/option.h',line:1}).total,1)
 }finally{old.close()}
})

test('diagnostics require the subject, constraint, language and an emission site',async()=>{
 const {discover}=await import('./dev-discover-docs.mjs')
 const source='diag.Diagnose(node, DiagKind::parse_foreign_func_must_declare_return_type);'
 const docs=['# Declaration','```cj','```',
   'A foreign function must declare its return type.',
   'The return type of a foreign function must match the target.',
   'The return type of a non-foreign function must be specified.']
 async function* files(){
  yield {repo:'spec',path:'Chapter_01_Types.md',text:docs.join('\n')}
  yield {repo:'implementation',path:'src/Parse.cpp',text:['namespace Cangjie {','// '+source,source,'}'].join('\n')}
  yield {repo:'other',path:'src/Parse.cpp',text:source}
 }
 const hits=[]
 for await(const row of discover(files))if(row.kind==='约束诊断')hits.push([row.from.start,row.to.repo,row.to.start,row.status])
 assert.deepEqual(hits,[[4,'implementation',3,'candidate']])
})
