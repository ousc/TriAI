import assert from 'node:assert/strict'
import {test} from 'node:test'
import {execFile} from 'node:child_process'
import {promisify} from 'node:util'
import {mkdir,mkdtemp,realpath,rename,rm,writeFile} from 'node:fs/promises'
import {tmpdir} from 'node:os'
import {join} from 'node:path'
import {buildNavigation,loadNavigation} from './dev-navigation.mjs'
import {usages,fileSymbols} from './dev-usages.mjs'

const run=promisify(execFile)
const env=Object.fromEntries(Object.entries(process.env).filter(([key])=>!key.startsWith('GIT_')))
async function git(cwd,...args){
 const {stdout}=await run('git',['-c','core.hooksPath=/dev/null','-c','core.autocrlf=false',
  '-c','user.email=test@example.invalid','-c','user.name=Test','-c','commit.gpgsign=false',...args],
  {cwd,encoding:'buffer',env:{...env,GIT_CONFIG_NOSYSTEM:'1',GIT_CONFIG_GLOBAL:'/dev/null'}})
 return stdout
}
test('commit navigation reuses renamed blobs, recomputes incoming candidates and isolates old commits',async t=>{
 const base=await realpath(await mkdtemp(join(tmpdir(),'triai-navigation-')))
 t.after(()=>rm(base,{recursive:true,force:true}))
 const repo=join(base,'repo')
 await mkdir(repo)
 await git(repo,'init','-q')
 const body='// atlasProbe()\n/* 🐝 */ atlasProbe();\n'
 const reads=[]
 async function pin(){
  await git(repo,'add','-A')
  await git(repo,'commit','-qm','pin')
  const commit=(await git(repo,'rev-parse','HEAD')).toString().trim()
  const dir=join(base,commit)
  const blobs=new Map((await git(repo,'ls-tree','-rz',commit)).toString().split('\0').filter(Boolean).map(row=>{
   const [info,path]=row.split('\t')
   return [path,info.split(' ')[2]]
  }))
  return {repo,dir,blobs,commit,git:async(cwd,...args)=>{
   if(args[0]==='cat-file')reads.push(args[2])
   return git(cwd,...args)
  }}
 }
 const write=(path,text)=>writeFile(join(repo,path),text)
 await write('before.ts',body)
 await write('about.txt','atlasProbe')
 await write('removed.ts','function deletedSymbol() {}')
 await write('binary.bin',Buffer.from([1,0,2]))
 const first=await pin()
 const initial=await buildNavigation(first)
 assert.equal(initial.summary.files,4)
 assert.equal(initial.summary.binary,1)
 assert.equal(initial.get('about.txt').items[0].provenance,'text')
 assert.deepEqual(initial.get('before.ts').items.filter(x=>x.name==='atlasProbe').map(x=>[x.line,x.kind,x.provenance]),[[2,'call','tree-sitter']])
 await rename(join(repo,'before.ts'),join(repo,'after.ts'))
 await rm(join(repo,'removed.ts'))
 await write('declare.ts','export function atlasProbe() {}')
 const second=await pin()
 await write('after.ts','// dirty working tree')
 reads.length=0
 const next=await buildNavigation(second)
 assert.equal(next.summary.reused,3)
 assert.deepEqual(reads,[second.blobs.get('declare.ts')])
 assert.equal(next.has('before.ts'),false)
 assert.equal(next.postings.has('deletedSymbol'),false)
 assert.ok((await loadNavigation(first)).has('before.ts'))
 await assert.rejects(loadNavigation({...second,blobs:first.blobs}))
 const nav=await loadNavigation(second)
 const result=await usages({...second,symbol:'atlasProbe',loadIndex:async()=>null,
  loadNavigation:async()=>nav,git:async()=>assert.fail('no rescan')})
 assert.deepEqual(result.items.map(x=>[x.path,x.kind,x.indexed]),[
  ['after.ts','call',false],['declare.ts','declaration',false],['about.txt','occurrence',false]])
 assert.equal(fileSymbols(null,'after.ts',Buffer.from(body),nav)[0].provenance,'tree-sitter')
 assert.deepEqual(fileSymbols(null,'after.ts',Buffer.from('wrong'),nav),[])
 await writeFile(join(base,'navigation-blobs',nav.get('declare.ts').key+'.json'),'bad')
 await assert.rejects(loadNavigation(second))
 reads.length=0
 await buildNavigation(second)
 assert.deepEqual(reads,[second.blobs.get('declare.ts')])
 assert.deepEqual((await loadNavigation(second)).postings.get('atlasProbe'),next.postings.get('atlasProbe'))
})
