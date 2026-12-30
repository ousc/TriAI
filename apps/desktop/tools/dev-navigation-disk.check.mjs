import test from 'node:test'
import assert from 'node:assert/strict'
import {execFile} from 'node:child_process'
import {promisify} from 'node:util'
import {mkdtemp,rm,writeFile,realpath,mkdir} from 'node:fs/promises'
import {join} from 'node:path'
import {tmpdir} from 'node:os'
import {buildNavigation,loadNavigation} from './dev-navigation.mjs'
const run=promisify(execFile)
test('disk-backed navigation keeps exact postings after reopening, rejects changed blobs',async t=>{
 const root=await realpath(await mkdtemp(join(tmpdir(),'nav-disk-')))
 t.after(()=>rm(root,{recursive:true,force:true}))
 const repo=join(root,'repo'),dir=join(root,'index')
 await mkdir(repo)
 const git=async(cwd,...args)=>(await run('/usr/bin/git',args,{cwd,encoding:'buffer',maxBuffer:4096*1024})).stdout
 await git(repo,'init','-q','--template=')
 for(let i=0;i<4097;i+=100)await Promise.all(Array.from({length:Math.min(100,4097-i)},(_,j)=>writeFile(join(repo,(i+j)+'.txt'),'Anchor_名字 '+(i+j))))
 await git(repo,'add','.')
 await git(repo,'-c','user.name=fixture','-c','user.email=test@example.invalid','-c','commit.gpgsign=false','commit','-qm','fixture')
 const commit=(await git(repo,'rev-parse','HEAD')).toString().trim()
 const args={repo,dir,git,commit}
 const index=await buildNavigation(args)
 assert.equal(index.size,4097)
 assert.equal(index.postings.has('anchor_名字'),false)
 const snapshot=await loadNavigation(args)
 const [path,i]=snapshot.postings.get('Anchor_名字').next().value
 assert.equal(snapshot.get(path).items[i].name,'Anchor_名字')
 assert.equal(snapshot.support(path),'text')
 await writeFile(join(root,'navigation-blobs',snapshot.get(path).key+'.json'),'invalid')
 const fresh=await loadNavigation(args)
 assert.throws(()=>fresh.get(path),/INDEX_NOT_READY/)
})
