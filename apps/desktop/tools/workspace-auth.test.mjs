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
 assert.throws(()=>users.manage(actor,{op:'save',id:actor.id,enabled:false,rights:[]}),/BAD_FRAME/)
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
 for(const [op,args] of [['index',{add:[{}]}],['acp',{}],['sync',{op:'save'}],['revoke',{}],['authorize',{}],['bundle',{}]])assert.throws(()=>requireRights(user,op,args),/PERMISSION/)
 users.manage(admin,{op:'save',id:user.id,enabled:true,rights:['read','ai']})
 requireRights(users.signed(req),'acp',{})
 users.manage(admin,{op:'save',id:user.id,enabled:false,rights:[]})
 assert(!users.signed(req))
})
