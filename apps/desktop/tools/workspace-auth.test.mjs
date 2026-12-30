import {pulls,disposePulls,gitCredentialEnvironment,receiveCallback} from './dev-pulls.mjs'
import {test} from 'node:test'
import assert from 'node:assert/strict'
import {mkdtempSync,readFileSync,rmSync,existsSync} from 'node:fs'
import {join} from 'node:path'
import {tmpdir} from 'node:os'
import {accounts,requireRights} from './workspace-auth.mjs'

test('bootstrap and account lifetimes',async t=>{
 const dir=mkdtempSync(join(tmpdir(),'triai-login-'))
 t.after(()=>rmSync(dir,{recursive:true,force:true}))
 const users=accounts(dir)
 let cookie
 const req={headers:{}},res={setHeader(k,v){cookie=v}}
 const auth=a=>users.auth(req,res,a)
 const profile={op:'register',name:'owner',password:'test password'}
 await assert.rejects(auth({op:'begin',provider:'github'}),/ADMIN_REQUIRED/)
 await assert.rejects(auth(profile),/INVALID_CODE/)
 const code=readFileSync(join(dir,'admin-code'),'utf8')
 const attempts=await Promise.allSettled([auth({...profile,code}),auth({...profile,code,name:'second'})])
 assert.equal(attempts.filter(r=>r.status==='fulfilled').length,1)
 assert(!existsSync(join(dir,'admin-code')))
 assert(cookie.includes('Max-Age=86400'))
 req.headers.cookie=cookie.split(';')[0]
 const actor=users.signed(req)
 assert(actor.admin)
 const query={op:'oauth'}
 assert.throws(()=>users.manage({admin:false},query),/PERMISSION/)
 const defaults=users.manage(actor,query)
 const override={...query,provider:'gitcode',client:'other-app'}
 assert.equal(users.manage(actor,override).gitcode,'other-app')
 assert.equal(accounts(dir).oauthClients().gitcode,'other-app')
 assert.deepEqual(users.manage(actor,{...override,client:null}),defaults)
 await assert.rejects(auth({...profile,code}),/AUTH/)
 assert.throws(()=>users.manage(actor,{op:'save',id:actor.id,enabled:false,rights:[]}),/SELF_EDIT/)
 const previous=req.headers.cookie
 await auth({op:'logout'})
 assert(!users.signed(req))
 await auth({...profile,name:actor.name,op:'login'})
 assert(!users.signed({headers:{cookie:previous}}))
 req.headers.cookie=cookie.split(';')[0]
 t.mock.method(Date,'now',()=>actor.expires+60000)
 assert(!users.signed(req))
})
test('provider binding and revocation',async t=>{
 const dir=mkdtempSync(join(tmpdir(),'triai-signup-'))
 t.after(()=>rmSync(dir,{recursive:true,force:true}))
 const users=accounts(dir)
 const req={headers:{}},res={setHeader(k,v){req.headers.cookie=v.split(';')[0]}}
 const auth=a=>users.auth(req,res,a)
 const {user:admin}=await auth({op:'register',name:'owner',password:'test password',code:readFileSync(join(dir,'admin-code'),'utf8')})
 t.mock.method(globalThis,'fetch',async url=>Response.json(url.endsWith('/user')?{login:'dev',id:123}:url.endsWith('/code')?{device_code:'d',user_code:'u',expires_in:900}:{access_token:'example'}))
 const start=Date.now()
 await auth({op:'begin',provider:'github'})
 t.mock.method(Date,'now',()=>start+10000)
 assert((await auth({op:'poll'})).register)
 assert(!users.signed(req)||users.signed(req).admin)
 const {user}=await auth({op:'register',name:'reader',password:'test password'})
 assert(!user.admin)
 assert.deepEqual(user.rights,['read','mcp','hosting'])
 assert.throws(()=>requireRights(user,'storage',{op:'status'}),/PERMISSION/)
 const reopened=accounts(dir)
 const session={web:true,hosting:reopened.hosting(user.id),canHost:()=>reopened.allowed(user.id,'hosting')}
 const call=(op,params)=>pulls(session,{op,params,provider:'github'})
 assert.equal((await call('status')).login,'dev')
 assert.deepEqual(reopened.hosting(admin.id).read('github'),{})
 assert.deepEqual(session.hosting.read('gitcode'),{})
 assert(!readFileSync(join(dir,'accounts.sqlite')).includes('example'))
 await call('save',{token:'test_manual_value'})
 disposePulls(session)
 assert.equal((await call('status')).manual,true)
 assert(!readFileSync(join(dir,'accounts.sqlite')).includes('test_manual_value'))
 await call('erase')
 assert((await call('status')).oauth)
 await call('logout')
 assert(!(await call('status')).connected)
 await auth({op:'begin',provider:'github'})
 Date.now.mock.mockImplementation(()=>start+20000)
 assert.equal((await auth({op:'poll'})).user.id,user.id)
 assert((await call('status')).connected)
 for(const [op,args] of [['index',{add:[{}]}],['acp',{}],['sync',{op:'save'}],['revoke',{}],['authorize',{}],['bundle',{}]])assert.throws(()=>requireRights(user,op,args),/PERMISSION/)
 const row=()=>users.manage(admin,{op:'list'}).find(r=>r.id===user.id)
 const save=(changes)=>users.manage(admin,{op:'save',...row(),...changes})
 const original=row()
 save({rights:['read','ai']})
 assert.deepEqual(gitCredentialEnvironment(session,'https://github.com/example/repo'),{})
 await assert.rejects(call('status'),/PERMISSION/)
 requireRights(users.signed(req),'acp',{})
 assert.throws(()=>users.manage(admin,{op:'save',...original}),/STALE/)
 assert.throws(()=>users.manage(user,{op:'list'}),/PERMISSION/)
 save({admin:true})
 assert(!users.signed(req))
 const promoted=(await auth({op:'login',name:'reader',password:'test password'})).user
 assert(promoted.admin&&users.allowed(user.id,'remove'))
 assert.equal(users.manage(promoted,{op:'list'}).length,2)
 save({admin:false,rights:row().memberRights})
 assert(!users.signed(req))
 assert.throws(()=>users.manage(promoted,{op:'list'}),/PERMISSION/)
 assert.deepEqual(row().rights,['read','ai'])
 assert(!users.allowed(user.id,'remove'))
 await auth({op:'login',name:'reader',password:'test password'})
 save({enabled:false})
 assert(!users.signed(req))
 await assert.rejects(auth({op:'login',name:'reader',password:'test password'}),/DISABLED/)
 save({enabled:true})
 assert((await auth({op:'login',name:'reader',password:'test password'})).user.enabled)
})
test('GitCode returns to sign-in and keeps the verified identity across logout',async t=>{
 const dir=mkdtempSync(join(tmpdir(),'triai-code-'))
 const previous=process.env.TRIAI_ORIGIN
 process.env.TRIAI_ORIGIN='https://example.org'
 t.after(()=>{
  if(previous===undefined)delete process.env.TRIAI_ORIGIN
  else process.env.TRIAI_ORIGIN=previous
  rmSync(dir,{recursive:true,force:true})
 })
 const users=accounts(dir)
 const req={headers:{}},res={setHeader(k,v){req.headers.cookie=v.split(';')[0]}}
 const auth=a=>users.auth(req,res,a)
 await auth({op:'register',name:'owner',password:'test password',code:readFileSync(join(dir,'admin-code'),'utf8')})
 t.mock.method(globalThis,'fetch',async url=>Response.json(url.endsWith('/user')?{login:'writer',id:456}:{access_token:'example-code-token'}))
 const {url}=await auth({op:'begin',provider:'gitcode'})
 const state=new URL(url).searchParams.get('state')
 let redirect
 receiveCallback({url:'/?code=verified&state='+state},{setHeader(){},writeHead(status,h){redirect=[status,h.Location]},end(){}})
 assert.deepEqual(redirect,[303,'/?oauth=signin'])
 assert.equal((await auth({op:'poll'})).platform,'gitcode/writer')
 const {user}=await auth({op:'register',name:'writer',password:'test password'})
 await auth({op:'logout'})
 const saved=accounts(dir).hosting(user.id)
 assert.equal(saved.read('gitcode').oauthLogin,'writer')
 assert.deepEqual(saved.read('github'),{})
})
