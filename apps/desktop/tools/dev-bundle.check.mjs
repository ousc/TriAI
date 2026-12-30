import test from 'node:test'
import assert from 'node:assert/strict'
import {mkdtemp,realpath,rm,mkdir,writeFile,readFile,symlink} from 'node:fs/promises'
import {join} from 'node:path'
import {tmpdir} from 'node:os'
import {createHash} from 'node:crypto'
import {Writable} from 'node:stream'
import {execFile} from 'node:child_process'
import {promisify} from 'node:util'

const run=promisify(execFile)
const hash=b=>createHash('sha256').update(b).digest('hex')
function sink(){
 const chunks=[],headers={}
 const res=new Writable({write(chunk,_encoding,next){chunks.push(chunk);next()}})
 res.setHeader=(k,v)=>{headers[k]=v}
 return {res,headers,data:()=>Buffer.concat(chunks)}
}

test('bundle exports only selected branch pins, committed objects and verified navigation',async t=>{
 const root=await realpath(await mkdtemp(join(tmpdir(),'triai-bundle-')))
 const env={HOME:process.env.HOME,TRIAI_DEV_APP:process.env.TRIAI_DEV_APP}
 t.after(async()=>{
  for(const [k,value] of Object.entries(env))if(value===undefined)delete process.env[k];else process.env[k]=value
  await rm(root,{recursive:true,force:true})
 })
 process.env.HOME=root
 process.env.TRIAI_DEV_APP=join(root,'app')
 const grammar=join(root,'app','Contents','Resources','staged')
 await mkdir(grammar,{recursive:true})
 await writeFile(join(grammar,'resources.json'),'{}')
 const {bundle}=await import('./dev-bundle.mjs')
 const {git,navigationDirectory,indexLocation}=await import('./dev-source.mjs')
 const {buildNavigation,loadNavigation}=await import('./dev-navigation.mjs')
 const repo=join(root,'project')
 await mkdir(repo)
 await git(repo,'init','--quiet','--template=')
 await writeFile(join(repo,'readme.md'),'only the committed revision')
 await git(repo,'add','readme.md')
 await git(repo,'-c','user.name=Test','-c','user.email=test@example.invalid','commit','-qm','fixture')
 const commit=(await git(repo,'rev-parse','HEAD')).toString().trim()
 const name='project',branch='main'
 const entry={item:{name,branches:[{name:branch,commit}]},repo,hash:hash(repo),origin:'https://private:secret@example.com/project'}
 const session={local:new Map([[name,entry]])}
 const request={repositories:[{name,url:null,branches:[branch]}],pins:[{name,branch,commit}]}
 await assert.rejects(bundle(session,{repositories:[{name:'other',branches:[branch]}]},sink().res),/FORBIDDEN/)
 await assert.rejects(bundle(session,{...request,pins:[{name,branch,commit:'0'.repeat(40)}]},sink().res),/STALE/)
 await assert.rejects(bundle(session,request,sink().res),/INDEX_NOT_READY/)
 const dir=navigationDirectory(entry,commit)
 await buildNavigation({dir,repo,git,commit})
 const first=sink()
 await bundle(session,request,first.res)
 assert.equal(first.headers['X-TriAI-Incomplete'],'1')
 const {parent,key}=await indexLocation(entry,branch,commit)
 const project=join(parent,key),store=join(project,'knowledge')
 const workspace='browser-'+entry.hash.slice(0,16)
 const payload=JSON.stringify({schema:'triai/1',release:commit})
 const oid=hash(payload)
 await mkdir(join(store,'objects'),{recursive:true})
 await writeFile(join(project,'profile.json'),'secret profile')
 await writeFile(join(project,'receipt.json'),JSON.stringify({workspace,release:commit,files:1,spans:1}))
 await writeFile(join(store,'policy.json'),JSON.stringify({workspace,replay:false,approved:{[commit]:oid},text_search:[]}))
 await writeFile(join(store,'objects',oid),payload)
 await writeFile(join(store,'objects',hash('')),'')
 await writeFile(join(store,'catalog.lbug'),'catalog')
 await writeFile(join(store,'selection.sha256'),hash('selection'))
 await writeFile(join(store,'workspace'),workspace)
 await writeFile(join(repo,'readme.md'),'private uncommitted text')
 const out=sink()
 await bundle(session,request,out.res)
 assert.equal(out.headers['X-TriAI-Incomplete'],'0')
 await writeFile(join(root,'bundle.tar.gz'),out.data())
 await run('/usr/bin/tar',['-xzf','bundle.tar.gz'],{cwd:root})
 const manifest=JSON.parse(await readFile(join(root,'repositories.json')))
 assert.deepEqual(manifest.repositories,request.repositories)
 const {pins:[pin]}=JSON.parse(await readFile(join(root,'bundle.json')))
 assert.equal(pin.commit,commit)
 const restored=await loadNavigation({dir:join(root,pin.navigation),commit})
 assert.equal(restored.get('readme.md').hash,hash('only the committed revision'))
 assert.equal(await readFile(join(root,pin.knowledge,'objects',oid),'utf8'),payload)
 const checksums=await readFile(join(root,'checksums.sha256'),'utf8')
 assert.doesNotMatch(checksums,/profile|\.git|secret/)
 for(const line of checksums.trim().split('\n')){
  const [sum,path]=line.split('  ')
  assert.equal(hash(await readFile(join(root,path))),sum)
 }
 await rm(join(store,'catalog.lbug'))
 await symlink(join(project,'profile.json'),join(store,'catalog.lbug'))
 await assert.rejects(bundle(session,request,sink().res),/INDEX_NOT_READY/)
})
