import assert from 'node:assert/strict'
import {test} from 'node:test'
import {mkdtemp,rm} from 'node:fs/promises'
import {homedir,tmpdir} from 'node:os'
import {join} from 'node:path'

// The query module derives its storage root at import time. Never write
// synthetic rows to a developer's profile, even when a test is interrupted.
test('atlas cursors span committed streams and enforce both endpoint grants',async t=>{
 const home=await mkdtemp(join(tmpdir(),'triai-atlas-'))
 t.after(()=>rm(home,{recursive:true,force:true}))
 const saved=process.env.HOME
 process.env.HOME=home
 let atlas,openBatch
 try{
  assert.equal(homedir(),home)
  ;({atlas}=await import('./dev-atlas.mjs'))
  ;({openBatch}=await import('./dev-pipeline.mjs'))
 }finally{if(saved===undefined)delete process.env.HOME;else process.env.HOME=saved}
 const pins=['a','b'].map(repo=>({repo,commit:repo.repeat(40),includeDirs:['api']}))
 const session={local:new Map(pins.map(({repo,commit,includeDirs})=>[repo,
  {item:{name:repo,branches:[{name:'main',commit}],includeDirs}}]))}
 const point=(i,path)=>({...pins[i],path,start:1,end:1,excerpt:'line',digest:'c'.repeat(64)})
 const from=point(0,'api/page.md'),to=point(1,'api/file.c')
 const dir=join(home,'Library/Application Support/com.ousc.triai/dev-host/production')
 for(const kind of ['docs','code']){
  const db=openBatch(dir,pins,kind)
  try{
   for(let i=0;i<(kind==='docs'?512:1);i++)db.add({from,to,claim:kind+i,kind,status:'candidate'})
   if(kind==='docs')for(let i=0;i<300;i++)db.add({from,to,claim:'link'+i,kind:'章节引用',status:'verified'})
   db.add({from,to:point(1,'internal/other.c'),claim:'hidden',kind,status:'candidate'})
   db.finish()
  }finally{db.close()}
 }
 const input={repo:from.repo,commit:from.commit,path:from.path}
 const page=await atlas(session,input)
 assert.ok(page.next>512,'raw cursor skips embedded hyperlinks')
 const cursor={...input,release:page.release,offset:page.next,batches:page.batches}
 const end=await atlas(session,cursor)
 assert.equal(end.next,null)
 const rows=[...page.items,...end.items]
 assert.equal(new Set(rows.map(r=>r.claim)).size,513)
 assert.ok(rows.every(r=>r.to.path===to.path&&r.kind!=='章节引用'))
 assert.ok(rows.some(r=>r.stream==='code'))
 await assert.rejects(atlas(session,{...cursor,release:'stale'}),/STALE/)
 await assert.rejects(atlas(session,{...input,path:'internal/a'}),/FORBIDDEN/)
 await assert.rejects(atlas(session,{...input,path:'api/../a'}),/BAD_FRAME/)
 const subset=await atlas(session,{...input,pins:[{name:'a',branch:'main',commit:from.commit}]})
 assert.deepEqual(subset.items,[])
})
