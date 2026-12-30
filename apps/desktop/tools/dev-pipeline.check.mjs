import test from 'node:test'
import assert from 'node:assert/strict'
import {verifyClauses,verifyGrammar} from './dev-verify-clauses.mjs'
import {verifyCode} from './dev-verify-code.mjs'
import {createHash} from 'node:crypto'

const endpoint=(path,start,text,repo='docs')=>({repo,commit:'7'.repeat(40),path,start,end:start,
 excerpt:text.split('\n')[start-1],digest:createHash('sha256').update(text).digest('hex')})

test('new terms need a definition and a governed use, not just a title or example',async()=>{
 const probe=async(def,use)=>{
  const a='# 新规则\n'+use,b='# 延时表达式\n'+def
  return verifyClauses({from:endpoint('A.md',2,a),to:endpoint('B.md',1,b),kind:'术语关联'},
    loc=>loc.path==='A.md'?a:b)
 }
 assert.equal((await probe('延时表达式是指推迟求值的表达式。','可以使用延时表达式。'))?.reverse,true)
 assert.equal(await probe('参见其他章节。','可以使用延时表达式。'),undefined)
 assert.equal(await probe('延时表达式是指推迟求值的表达式。','反例：可以使用延时表达式。'),undefined)
})
test('a normative grammar edge cannot cross an intervening heading',async()=>{
 const text='lazyRule : IDENT ;\n## Another\n`lazyRule` 必须有名字。'
 assert.equal(await verifyGrammar({from:endpoint('A.md',1,text),to:endpoint('A.md',3,text),kind:'语义约束'},()=>text),undefined)
})
test('a commented include cannot establish a source dependency',async()=>{
 const t='#pragma once'
 for(const f of ['// #include <lib/foo.h>','/*\n#include <lib/foo.h>\n*/']){
  const row={from:endpoint('x.cpp',f.startsWith('/*')?2:1,f,'app'),to:endpoint('include/lib/foo.h',1,t,'library'),kind:'include',claim:'#include lib/foo.h'}
  assert.equal(await verifyCode(row,p=>p===row.from?f:t),undefined)
 }
})

test('cross-repository insertion and reversal preserve snapshots and reject lookalike headers',async t=>{
 const {auditTransition}=await import('./dev-pipeline-audit.mjs')
 const {mkdtemp,realpath,mkdir,writeFile,rm}=await import('node:fs/promises')
 const {tmpdir}=await import('node:os')
 const {join}=await import('node:path')
 const {execFile}=await import('node:child_process')
 const {promisify}=await import('node:util')
 const root=await realpath(await mkdtemp(join(tmpdir(),'pipeline-test-')))
 t.after(()=>rm(root,{recursive:true,force:true}))
 async function pin(repo,path,source){
  const cwd=join(root,repo)
  const git=async(...args)=>(await promisify(execFile)('/usr/bin/git',args,{cwd})).stdout.trim()
  await mkdir(join(cwd,'include','unit'),{recursive:true})
  await git('init','-q','--template=')
  await writeFile(join(cwd,path),source)
  await git('add',path)
  await git('-c','user.name=test','-c','user.email=test@example.invalid','-c','commit.gpgsign=false','commit','-qm','pin')
  return {cwd,repo,commit:await git('rev-parse','HEAD')}
 }
 const lib=await pin('lib','include/unit/item.h','#pragma once\n')
 const before=[lib,await pin('app','a.cpp','// #include <unit/item.h>\n')]
 const after=[lib,await pin('app','a.cpp','#include <unit/item.h>\n')]
 assert.equal((await auditTransition(root,before,after,'code')).total,1)
 assert.equal((await auditTransition(root,after,before,'code')).total,0)
 const other=await pin('other','include/unit/item.h','#pragma once\n')
 const change=await auditTransition(root,after,[...after,other],'code')
 assert.equal(change.total,0)
 assert.equal(change.contextChanges,1)
})
