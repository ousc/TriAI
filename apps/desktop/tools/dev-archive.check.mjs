import {test} from 'node:test'
import assert from 'node:assert/strict'
import {execFile} from 'node:child_process'
import {promisify} from 'node:util'
import {tmpdir} from 'node:os'
import {join} from 'node:path'
import {chmod,mkdtemp,realpath,mkdir,rm,writeFile,readdir,readFile,symlink,lstat} from 'node:fs/promises'
import {ensureArchive,openArchive} from './dev-archive.mjs'
const run=promisify(execFile)
async function git(cwd,...args){
  const env={PATH:'/usr/bin:/bin',GIT_CONFIG_GLOBAL:'/dev/null',GIT_CONFIG_NOSYSTEM:'1'}
  return (await run('/usr/bin/git',['-c','user.name=Test','-c','user.email=test@example.invalid',...args],{cwd,env})).stdout.trim()
}
async function fixture(t){
  const root=await realpath(await mkdtemp(join(tmpdir(),'triai-capture-')))
  t.after(()=>rm(root,{recursive:true,force:true}))
  const repo=join(root,'managed'),dir=join(root,'archive')
  await mkdir(repo)
  await git(repo,'init','-q','--template=')
  await git(repo,'symbolic-ref','HEAD','refs/heads/main')
  const save=async value=>{
    await writeFile(join(repo,'file.txt'),value)
    await git(repo,'add','.')
    await git(repo,'commit','-qm',value)
    return git(repo,'rev-parse','HEAD')
  }
  await symlink('file.txt',join(repo,'link'))
  const parent=await save('before')
  const commit=await save('after')
  await git(repo,'checkout','-qb','private',parent)
  const other=await save('private')
  return {dir,repo,parent,commit,other}
}
test('capture only the granted closure and restore raw trees after losing the source',async t=>{
  const input=await fixture(t),{dir,repo,commit,parent,other}=input
  const store=await ensureArchive(input)
  await rm(repo,{recursive:true})
  assert.equal(await openArchive({dir,commit}),store)
  assert.equal(await git(store,'show',parent+':file.txt'),'before')
  assert.equal(await git(store,'show',commit+':file.txt'),'after')
  assert.equal(await git(store,'show',parent+':link'),'file.txt')
  await assert.rejects(git(store,'cat-file','-e',other))
  await assert.rejects(openArchive({dir,commit:other}),/ARCHIVE_INCOMPLETE/)
  assert.equal(await ensureArchive(input),store)
  for(const file of await readdir(join(store,'objects','pack'))){
    assert.equal((await lstat(join(store,'objects','pack',file))).nlink,1)
  }
})
test('concurrent pins share one object database, with no duplicate pack on recapture',async t=>{
  const input=await fixture(t),{dir,repo,commit,parent,other}=input
  const paths=await Promise.all([parent,commit,other,commit].map(commit=>ensureArchive({repo,dir,commit})))
  assert.equal(new Set(paths).size,1)
  const store=paths[0],packs=join(store,'objects','pack')
  const before=await readdir(packs)
  await ensureArchive(input)
  assert.deepEqual(await readdir(packs),before)
  await rm(repo,{recursive:true})
  for(const tip of [parent,commit,other])assert.equal(await openArchive({dir,commit:tip}),store)
  assert.equal(await git(store,'rev-list','--count','--all'),'3')
})
test('a failed capture never moves earlier pins and corrupted packs fail closed',async t=>{
  const input=await fixture(t),{dir,repo,commit}=input
  const store=await ensureArchive(input)
  const missing='a'.repeat(40)
  await assert.rejects(ensureArchive({repo,dir,commit:missing}),/ARCHIVE_INCOMPLETE/)
  await assert.rejects(openArchive({dir,commit:missing}),/ARCHIVE_INCOMPLETE/)
  assert.equal(await openArchive({dir,commit}),store)
  const packs=join(store,'objects','pack')
  const pack=join(packs,(await readdir(packs)).find(file=>file.endsWith('.pack')))
  const bytes=await readFile(pack)
  bytes[24]^=1
  await chmod(pack,0o600)
  await writeFile(pack,bytes)
  await assert.rejects(openArchive({dir,commit}),/ARCHIVE_INCOMPLETE/)
})
test('reject dependencies on an external object store and untrusted selectors',async t=>{
  const input=await fixture(t)
  const store=await ensureArchive(input)
  const info=join(store,'objects','info')
  await mkdir(info,{recursive:true})
  await writeFile(join(info,'alternates'),join(input.repo,'.git','objects')+'\n')
  await assert.rejects(openArchive(input),/ARCHIVE_INCOMPLETE/)
  await assert.rejects(ensureArchive({...input,commit:'HEAD'}),/ARCHIVE_INCOMPLETE/)
})

test('preview uses the pinned blob and rechecks access on every warm read',async t=>{
  const {source}=await import('./dev-source.mjs')
  const {repo,commit,other}=await fixture(t)
  const entry={repo,item:{branches:[{name:'main',commit}]}}
  const session={local:new Map([['project',entry]])}
  const args={name:'project',branch:'main',commit,path:'file.txt',preview:true}
  const read=()=>source(session,'source',args)
  assert.equal((await read()).body,'after')
  const preview=await read()
  assert.equal(preview.deferred,true)
  const metadata=await source(session,'source',{...args,preview:false,symbolsOnly:true})
  assert.equal(metadata.digest,preview.digest)
  assert.ok(Array.isArray(metadata.symbols))
  assert.equal(metadata.body,undefined)
  entry.item.includeDirs=['docs']
  await assert.rejects(read,/FORBIDDEN/)
  entry.item.includeDirs=[]
  entry.item.branches[0].commit=other
  await assert.rejects(read,/FORBIDDEN/)
  assert.equal((await source(session,'source',{...args,commit:other})).body,'private')
  session.local.clear()
  await assert.rejects(read,/FORBIDDEN/)
})
