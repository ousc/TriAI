import {test} from 'node:test'
import assert from 'node:assert/strict'
import {execFile} from 'node:child_process'
import {promisify} from 'node:util'
import {createHash} from 'node:crypto'
import {mkdir,mkdtemp,realpath,rm,writeFile} from 'node:fs/promises'
import {tmpdir} from 'node:os'
import {join} from 'node:path'
import {usages,projection} from './dev-usages.mjs'

const run=promisify(execFile)
const env=Object.fromEntries(Object.entries(process.env).filter(([key])=>!key.startsWith('GIT_')))
async function git(cwd,...args){
 const {stdout}=await run('git',['-c','core.hooksPath=/dev/null','-c','core.autocrlf=false',
  '-c','user.email=test@example.invalid','-c','user.name=Test','-c','commit.gpgsign=false',...args],
  {cwd,encoding:'buffer',env:{...env,GIT_CONFIG_NOSYSTEM:'1',GIT_CONFIG_GLOBAL:'/dev/null'}})
 return stdout
}
async function fixture(t,files){
 const repo=await realpath(await mkdtemp(join(tmpdir(),'triai-usages-')))
 t.after(()=>rm(repo,{recursive:true,force:true}))
 await git(repo,'init','-q')
 await Promise.all([...files].map(([path,source])=>writeFile(join(repo,path),source)))
 await git(repo,'add','--','.')
 await git(repo,'commit','-qm','pinned')
 const commit=(await git(repo,'rev-parse','HEAD')).toString().trim()
 const tree=(await git(repo,'ls-tree','-rz',commit)).toString()
 const blobs=new Map(tree.split('\0').filter(Boolean).map(row=>{
   const [info,path]=row.split('\t')
   return [path,info.split(' ')[2]]
 }))
 return {repo,git,commit,blobs,loadIndex:async()=>null}
}

test('declarations and calls use pinned Git blobs, never comments, literals or parameter names',async t=>{
 const files=new Map()
 function add(exts,decl,call,comment='//',literal='"atlasProbe(9)"'){
  for(const ext of exts.split(' ')){
   const text=[comment+' atlasProbe(0)',decl,call,comment+' atlasProbe(inputValue)',literal].join('\r\n')
   files.set('file.'+ext,text)
  }
 }
 add('c cc cpp cxx c++ h hh hpp hxx inl ipp tpp ixx cppm m mm','int atlasProbe(int inputValue) { return inputValue; }','void useIt() { /* 🐝 */ atlasProbe(1); }','//','const char *s="atlasProbe(9)";')
 add('ts tsx js jsx mts mtsx mjs mjsx cjs cts cjsx ctsx ets','function atlasProbe(inputValue) { return inputValue; }','atlasProbe(1);')
 add('cj','func atlasProbe(inputValue: Int64): Int64 { return inputValue }','func useIt() { atlasProbe(1) }')
 add('rs','fn atlasProbe(inputValue: i32) -> i32 { inputValue }','fn useIt() { atlasProbe(1); }')
 add('java cs','class Demo { int atlasProbe(int inputValue) { return inputValue; }','void useIt() { atlasProbe(1); } }','//','// "atlasProbe(9)"')
 add('kt kts','fun atlasProbe(inputValue: Int) = inputValue','fun useIt() { atlasProbe(1) }')
 add('go','func atlasProbe(inputValue int) int { return inputValue }','func useIt() { atlasProbe(1) }')
 add('swift','func atlasProbe(_ inputValue: Int) -> Int { return inputValue }','atlasProbe(1)')
 add('scala','def atlasProbe(inputValue: Int): Int = inputValue','atlasProbe(1)')
 add('dart','int atlasProbe(int inputValue) { return inputValue; }','void useIt() { atlasProbe(1); }')
 add('py pyi','def atlasProbe(inputValue): return inputValue','atlasProbe(1)','#')
 add('rb','def atlasProbe(inputValue); inputValue; end','atlasProbe(1)','#')
 add('php','function atlasProbe($inputValue) { return $inputValue; }','atlasProbe(1);','#')
 add('sh bash zsh','atlasProbe() { echo "$1"; }','atlasProbe 1','#')
 const ctx=await fixture(t,files)
 await writeFile(join(ctx.repo,'file.ts'),'// Working tree differs from the queried commit')
 const result=await usages({...ctx,symbol:'atlasProbe'})
 assert.equal(result.truncated,false)
 const params=await usages({...ctx,symbol:'inputValue'})
 assert.equal(params.truncated,false)
 for(const [path,text] of files)await t.test(path,()=>{
  const lines=text.split('\r\n')
  const hits=result.items.filter(hit=>hit.path===path)
  assert.deepEqual(hits.map(hit=>[hit.line,hit.column,hit.kind,hit.indexed]),[
   [2,lines[1].indexOf('atlasProbe')+1,'declaration',false],
   [3,lines[2].indexOf('atlasProbe')+1,'call',false]
  ])
  assert.deepEqual(params.items.filter(hit=>hit.path===path&&hit.kind!=='occurrence'),[])
 })
})

test('an archived role wins over a lexical candidate at the same UTF-8 offset',async t=>{
 const path='exact.ts',text='/* 🐝 */ const atlasProbe = 0;\natlasProbe(1);\n'
 const ctx=await fixture(t,new Map([[path,text]]))
 const hash=bytes=>createHash('sha256').update(bytes).digest('hex')
 const tag=JSON.stringify([null,[...Buffer.from(path)]])
 const blob=JSON.stringify([hash(text)])
 const lo=Buffer.byteLength(text.slice(0,text.indexOf('atlasProbe'))),hi=lo+'atlasProbe'.length
 const occurrence=JSON.stringify(['1',String(lo),String(hi),'decl','0'])
 const payload=JSON.stringify({
  schema:'triai/1',release:ctx.commit,rows:[['fileIn',[0,1,2,3]]],
  dictionary:[[1,'file',JSON.stringify([tag,blob])],[2,'path',JSON.stringify([tag])],[3,'blob',blob],
   [4,'occurrence',JSON.stringify([tag,blob,occurrence])]],
  objects:[[3,Buffer.from(text).toString('base64')]]
 })
 const workspace='fixture'
 await mkdir(join(ctx.repo,'objects'))
 await writeFile(join(ctx.repo,'objects',hash(payload)),payload)
 await writeFile(join(ctx.repo,'policy.json'),JSON.stringify({
  workspace,approved:{[ctx.commit]:hash(payload)},
  text_search:[{release:ctx.commit,spans:[{kind:'symbol',entity:4,object:3,lo,hi}]}]
 }))
 const loadIndex=()=>projection(ctx.repo,workspace,ctx.commit)
 const result=await usages({...ctx,loadIndex,symbol:'atlasProbe'})
 assert.deepEqual(result.items.map(({line,column,kind,indexed})=>[line,column,kind,indexed]),
   [[1,text.indexOf('atlasProbe')+1,'declaration',true],[2,1,'call',false]])
 const archived=await usages({...ctx,loadIndex,symbol:'atlasProbe',git:async()=>{throw Error('Unavailable')}})
 assert.deepEqual(archived.items,[result.items[0]])
 assert.equal(archived.truncated,true)
})

test('all indexed hits are reachable, unrelated parse gaps never truncate a symbol',async()=>{
 const path='feature.ts'
 const blobs=new Map([[path,'abc']])
 const file={oid:'abc',items:Array.from({length:1000},(_,i)=>({line:i+1,column:1,kind:'call'})),lines:{}}
 const nav=new Map([[path,file]])
 nav.summary={partial:105,large:2}
 nav.postings=new Map([['run',file.items.map((_,i)=>[path,i])]])
 const query=(cursor,commit='a')=>usages({symbol:'run',commit,blobs,cursor,loadIndex:async()=>null,loadNavigation:async()=>nav})
 const first=await query()
 assert.ok(first.next)
 await assert.rejects(query(first.next,'b'),/STALE/)
 const last=await query(first.next)
 assert.equal(last.next,undefined)
 assert.equal(last.truncated,false)
 assert.deepEqual([...first.items,...last.items].map(h=>h.line),file.items.map(h=>h.line))
 await assert.rejects(query(first.next),/STALE/)
})
