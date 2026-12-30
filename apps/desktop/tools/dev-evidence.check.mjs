import assert from 'node:assert/strict'
import {test} from 'node:test'
import {createHash} from 'node:crypto'
import {execFile} from 'node:child_process'
import {promisify} from 'node:util'
import {mkdtemp,mkdir,realpath,rm,symlink,writeFile} from 'node:fs/promises'
import {tmpdir} from 'node:os'
import {join} from 'node:path'
import {evidence} from './dev-evidence.mjs'

const exec=promisify(execFile)
async function git(cwd,...args){
 const env={PATH:'/usr/bin:/bin',GIT_CONFIG_NOSYSTEM:'1',GIT_CONFIG_GLOBAL:'/dev/null'}
 return (await exec('/usr/bin/git',['-c','core.hooksPath=/dev/null','-c','core.autocrlf=false',
  '-c','user.email=test@example.invalid','-c','user.name=Test','-c','commit.gpgsign=false',...args],{cwd,env})).stdout.trim()
}

async function fixture(t){
 const dir=await realpath(await mkdtemp(join(tmpdir(),'triai-evidence-')))
 t.after(()=>rm(dir,{recursive:true,force:true}))
 const session={local:new Map()}
 async function add(name,path,text){
  const repo=join(dir,name)
  await mkdir(repo)
  await git(repo,'init','--quiet')
  await writeFile(join(repo,path),text)
  await symlink(path,join(repo,'shortcut'))
  await writeFile(join(repo,'binary'),Buffer.from([0,1,2]))
  async function commit(){
   await git(repo,'add','-A')
   await git(repo,'commit','-qm','tracked')
   const commit=await git(repo,'rev-parse','HEAD')
   session.local.set(name,{repo,item:{name,branches:[{name:'main',commit}]}})
   return {repo:name,commit,path}
  }
  const pin=await commit()
  return {pin,repo,commit}
 }
 return {session,add}
}

test('search interleaves exact, active Git versions and rejects symlinks and ungranted paths',async t=>{
 const {session,add}=await fixture(t)
 const text='# Scope\r\n[A+B] uses Compiler\r\n'
 const a=await add('spec','第 1 章.md',text)
 const b=await add('compiler','header.hpp','class Compiler {};\n'+'// Compiler\n'.repeat(200))
 await writeFile(join(a.repo,a.pin.path),'uncommitted')
 const query=args=>evidence(session,args)
 const result=await query({op:'search',query:'Compiler'})
 assert.equal(result.partial,true)
 assert.ok(JSON.stringify(result).length<8000)
 assert.deepEqual(result.items.slice(0,2).map(r=>r.repo),['spec','compiler'])
 assert.deepEqual(result.items[0],{...a.pin,start:2,end:2,text:'[A+B] uses Compiler'})
 assert.equal(result.items[1].commit,b.pin.commit)
 const read=await query({op:'read',...a.pin,start:1,end:2})
 assert.equal(read.text,'# Scope\n[A+B] uses Compiler')
 assert.equal(read.digest,createHash('sha256').update(text).digest('hex'))
 assert.equal((await query({op:'search',repo:'spec',query:'[A+B]'})).items.length,1)
 assert.deepEqual(await query({op:'search',repo:'compiler',query:'[A+B]'}),{items:[],partial:false})
 await assert.rejects(query({op:'search',repo:'secret',query:'secret'}),/FORBIDDEN/)
 await assert.rejects(query({op:'search',query:'a\nb'}),/BAD_FRAME/)
 for(const path of ['shortcut','binary','../secret','/private','*','./shortcut',':(glob)*']){
  await assert.rejects(query({op:'read',...a.pin,path,start:1,end:1}),/BINARY|STALE|BAD_FRAME/)
 }
 await assert.rejects(query({op:'read',...a.pin,commit:b.pin.commit,start:1,end:1}),/STALE/)
 await assert.rejects(query({op:'read',...a.pin,start:1,end:9}),/STALE/)
 session.local.set('other',{...session.local.get('compiler'),item:{...session.local.get('compiler').item,name:'spec'}})
 await assert.rejects(query({op:'search',repo:'spec',query:'Compiler'}),/AMBIGUOUS/)
 await assert.rejects(query({op:'read',...a.pin,start:1,end:1}),/AMBIGUOUS/)
})

test('locate requires an unchanged, unambiguous whole-line range on a newly pinned commit',async t=>{
 const {session,add}=await fixture(t)
 const a=await add('spec','spec.md','one\ntwo\n')
 const text='one\ntwo'
 const original=await evidence(session,{op:'locate',...a.pin,text})
 assert.equal(original.start,1)
 await writeFile(join(a.repo,a.pin.path),'zero\r\none\r\ntwo\r\nend')
 const moved=await a.commit()
 await assert.rejects(evidence(session,{op:'locate',...a.pin,text}),/STALE/)
 const newer=await evidence(session,{op:'locate',...moved,text})
 assert.equal(newer.start,2)
 assert.equal(newer.end,3)
 assert.notEqual(newer.digest,original.digest)
 assert.deepEqual(newer,await evidence(session,{op:'read',...moved,start:2,end:3}))
 await assert.rejects(evidence(session,{op:'locate',...moved,text:'on'}),/STALE/)
 await writeFile(join(a.repo,a.pin.path),text+'\n'+text)
 const duplicate=await a.commit()
 await assert.rejects(evidence(session,{op:'locate',...duplicate,text}),/AMBIGUOUS/)
 const pending=evidence(session,{op:'read',...duplicate,start:1,end:1})
 session.local=new Map()
 await assert.rejects(pending,/STALE/)
})
