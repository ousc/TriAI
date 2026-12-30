import {DatabaseSync} from 'node:sqlite'
import {randomBytes,createHash,scrypt,timingSafeEqual} from 'node:crypto'
import {promisify} from 'node:util'
import {join} from 'node:path'
import {readFileSync,writeFileSync,unlinkSync,existsSync} from 'node:fs'
import {hostingVault} from './workspace-hosting.mjs'
import {clients,pulls,disposePulls,retainProvider} from './dev-pulls.mjs'

const permissions=['read','ai','mcp','index','sync','add','remove','storage','hosting','export']
const digest=v=>createHash('sha256').update(v).digest('hex')
const token=()=>randomBytes(32).toString('hex')
const fail=msg=>{throw Error(msg)}
const lifetime=24*3600
const derive=promisify(scrypt)
const cookie=(req,key)=>req.headers.cookie?.split(/; */).find(s=>s.startsWith(key+'='))?.slice(key.length+1)
function setCookie(res,key,value,age){
 res.setHeader('Set-Cookie',key+'='+value+'; Path=/; HttpOnly; Secure; SameSite=Strict; Max-Age='+age)
}
export function accounts(dir){
 const db=new DatabaseSync(join(dir,'accounts.sqlite'))
 db.exec(`CREATE TABLE IF NOT EXISTS users(
 id TEXT PRIMARY KEY, name TEXT UNIQUE COLLATE NOCASE, salt TEXT, password BLOB,
 identity TEXT UNIQUE, platform TEXT, admin INTEGER, enabled INTEGER, rights TEXT);
 CREATE TABLE IF NOT EXISTS oauth_clients(provider TEXT PRIMARY KEY,client TEXT NOT NULL);
 CREATE TABLE IF NOT EXISTS sessions(key TEXT PRIMARY KEY,user TEXT,expires INTEGER);
 CREATE INDEX IF NOT EXISTS expiry ON sessions(expires)`)
 const sql=q=>db.prepare(q)
 const hosting=hostingVault(db,dir)
 const defaults=['read','mcp','hosting']
 function oauthClients(){
  const values={...clients}
  for(const {provider,client} of sql('SELECT * FROM oauth_clients').all())values[provider]=client
  return values
 }
 const first=()=>!sql('SELECT 1 FROM users LIMIT 1').get()
 const code=join(dir,'admin-code')
 if(first()&&!existsSync(code))writeFileSync(code,randomBytes(16).toString('hex')+'\n',{flag:'wx',mode:0o600})
 const pending=new Map()
 function forget(key){
  const state=pending.get(key)
  if(state){disposePulls(state);clearTimeout(state.timer);pending.delete(key)}
 }
 function project(u){
  return {id:u.id,name:u.name,admin:!!u.admin,enabled:!!u.enabled,platform:u.platform,
   rights:u.admin?permissions:JSON.parse(u.rights),expires:u.expires}
 }
 const lookup=id=>sql('SELECT * FROM users WHERE id=?').get(id)
 function signed(req){
  const key=digest(cookie(req,'__Host-triai')??'')
  const user=sql('SELECT users.*,expires FROM sessions JOIN users ON user=id WHERE key=? AND enabled=1 AND expires>?').get(key,Date.now())
  return user&&project(user)
 }
 function issue(res,u){
  if(!u?.enabled)fail('DISABLED')
  const secret=token(),expires=Date.now()+lifetime*1000
  sql('DELETE FROM sessions WHERE expires<=?').run(Date.now())
  sql('INSERT INTO sessions VALUES(?,?,?)').run(digest(secret),u.id,expires)
  setCookie(res,'__Host-triai',secret,lifetime)
  return {user:project({...u,expires})}
 }
 async function auth(req,res,a){
  const key=digest(cookie(req,'__Host-enroll')??'')
  const state=pending.get(key)
  if(a.op==='status')return {first:first(),user:signed(req)}
  if(a.op==='logout'){
   sql('DELETE FROM sessions WHERE key=?').run(digest(cookie(req,'__Host-triai')??''))
   setCookie(res,'__Host-triai','',0);forget(key);return {}
  }
  if(a.op==='begin'){
   if(first())fail('ADMIN_REQUIRED')
   if(!['github','gitcode'].includes(a.provider))fail('BAD_FRAME')
   forget(key)
   const secret=token(),id=digest(secret),flow={provider:a.provider,signIn:true}
   const result=await pulls(flow,{provider:a.provider,op:'login'},oauthClients())
   flow.timer=setTimeout(()=>forget(id),900000)
   pending.set(id,flow)
   setCookie(res,'__Host-enroll',secret,900)
   return result
  }
  if(a.op==='poll'){
   if(!state||first())fail('EXPIRED')
   const r=await pulls(state,{provider:state.provider,op:'poll'})
   if(r.pending)return r
   if(!r.subject||pending.get(key)!==state)fail('AUTH')
   state.identity=state.provider+':'+r.subject
   state.platform=state.provider+'/'+r.login
   const u=sql('SELECT * FROM users WHERE identity=?').get(state.identity)
   if(u){
    if(u.enabled&&allowed(u.id,'hosting'))retainProvider(state,hosting(u.id))
    forget(key)
    return issue(res,u)
   }
   return {register:true,platform:state.platform}
  }
  const name=typeof a.name==='string'?a.name.trim():''
  if(!/^[a-zA-Z0-9_.-]{3,48}$/.test(name)||typeof a.password!=='string'||a.password.length>256)fail('INVALID_ACCOUNT')
  if(a.op==='login'){
   const u=sql('SELECT * FROM users WHERE name=?').get(name)
   const test=await derive(a.password,u?.salt??token(),64)
   if(!u||!timingSafeEqual(test,u.password))fail('BAD_LOGIN')
   return issue(res,lookup(u.id))
  }
  if(a.op!=='register'||a.password.length<10)fail('WEAK_PASSWORD')
  const admin=first()
  if(admin){
   if(typeof a.code!=='string'||!timingSafeEqual(Buffer.from(digest(a.code.trim())),Buffer.from(digest(readFileSync(code,'utf8').trim()))))fail('INVALID_CODE')
  }else if(!state?.identity)fail('AUTH')
  const salt=token(),password=await derive(a.password,salt,64)
  // No await between the final bootstrap check and the unique insert.
  if(admin!==first()||!admin&&pending.get(key)!==state)fail('EXPIRED')
  const id=token()
  if(!sql('INSERT OR IGNORE INTO users VALUES(?,?,?,?,?,?,?,1,?)').run(id,name,salt,password,
    admin?null:state.identity,admin?null:state.platform,Number(admin),JSON.stringify(defaults)).changes)fail('ACCOUNT_EXISTS')
  if(admin)unlinkSync(code)
  else retainProvider(state,hosting(id))
  forget(key)
  return issue(res,lookup(id))
 }
 function manage(actor,a){
  if(!actor.admin||!sql('SELECT 1 FROM users WHERE id=? AND admin=1 AND enabled=1').get(actor.id))fail('PERMISSION')
  if(a.op==='oauth'){
   if(a.provider!==undefined){
    if(!Object.hasOwn(clients,a.provider))fail('BAD_FRAME')
    if(a.client===null)sql('DELETE FROM oauth_clients WHERE provider=?').run(a.provider)
    else{
     if(typeof a.client!=='string'||!/^[a-zA-Z0-9._-]{1,256}$/.test(a.client))fail('BAD_FRAME')
     sql('INSERT OR REPLACE INTO oauth_clients VALUES(?,?)').run(a.provider,a.client)
    }
   }
   return oauthClients()
  }
  if(a.op==='save'){
   const u=lookup(a.id)
   if(!u||typeof a.enabled!=='boolean'||!Array.isArray(a.rights)||a.rights.some(r=>!permissions.includes(r)))fail('BAD_FRAME')
   if(u.id===actor.id)fail('SELF_EDIT')
   const admin=a.admin??false
   if(typeof admin!=='boolean'||(admin&&!u.admin&&!a.enabled))fail('BAD_FRAME')
   if(a.version!==version(u))fail('STALE')
   // Keep the user's ordinary permissions separate from effective admin permissions.
   const rights=admin?u.rights:JSON.stringify([...new Set(a.rights)])
   db.exec('BEGIN IMMEDIATE')
   try{
    const changed=sql('UPDATE users SET admin=?,enabled=?,rights=? WHERE id=? AND admin=? AND enabled=? AND rights=? AND EXISTS(SELECT 1 FROM users WHERE id=? AND admin=1 AND enabled=1)')
     .run(Number(admin),Number(a.enabled),rights,u.id,u.admin,u.enabled,u.rights,actor.id)
    if(!changed.changes)fail('STALE')
    if(!a.enabled||admin!==!!u.admin)sql('DELETE FROM sessions WHERE user=?').run(u.id)
    db.exec('COMMIT')
   }catch(e){db.exec('ROLLBACK');throw e}
  }else if(a.op!=='list')fail('BAD_FRAME')
  return sql('SELECT id,name,platform,admin,enabled,rights FROM users ORDER BY admin DESC,name').all()
   .map(u=>({...project(u),memberRights:JSON.parse(u.rights),version:version(u)}))
 }
 function version(u){return digest(JSON.stringify([u.id,u.admin,u.enabled,u.rights]))}
 function allowed(id,right){
  const u=lookup(id)
  return !!u?.enabled&&(!!u.admin||JSON.parse(u.rights).includes(right))
 }
 return {auth,signed,manage,allowed,oauthClients,hosting}
}
export function requireRights(user,op,a){
 const check=r=>{if(!user.rights.includes(r))fail('PERMISSION')}
 check('read')
 const right={keys:'mcp',models:'ai',acp:'ai',bundle:'export',authorize:'add',revoke:'remove',pulls:'hosting'}[op]
 if(right)check(right)
 if(!user.admin&&['storage','bundle'].includes(op))fail('PERMISSION')
 if(op==='sync'&&a.op!=='list'){check('sync');if(a.op!=='remove')check('index')}
 if(op==='index'&&(a.add||a.action))check('index')
 if(op==='index'&&a.action&&!user.rights.includes('sync'))a.noSync=true
 if(op==='local'&&!user.rights.includes('add'))delete a.tracked
}
