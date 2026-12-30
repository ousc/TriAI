import {DatabaseSync} from 'node:sqlite'
import {createHash,randomBytes} from 'node:crypto'
import {join} from 'node:path'

const hash=v=>createHash('sha256').update(v).digest('hex')
const secret=()=>randomBytes(32).toString('hex')
const fail=code=>{throw Error(code)}
const string={type:'string'},integer={type:'integer',minimum:1}
function tool(name,description,properties={},required=Object.keys(properties)){
 return {name:'triai_'+name,description,inputSchema:{type:'object',properties,required,additionalProperties:false},annotations:{readOnlyHint:true}}
}
const pin={repo:string,commit:string}
const tools=[
 tool('repositories','List granted repositories, branches and current revisions'),
 tool('directory','List immediate children. Pass an empty folder for root.',{...pin,folder:string}),
 tool('search','Find source text within one granted revision.',{...pin,query:string}),
 tool('read','Read source lines with digest. Lines are 1-based and inclusive.',{...pin,path:string,start:integer,end:integer}),
 tool('references','Find indexed references with evidence and verification status.',{...pin,path:string}),
 tool('usages','Find symbol occurrences, not proof of a call. Use cursor to continue.',{...pin,symbol:string,cursor:string},['repo','commit','symbol'])
]
function endpoint(value){
 const u=new URL(value)
 if(u.username||u.password||u.search||u.hash||u.pathname!=='/'||
    u.protocol!=='https:'&&!(u.protocol==='http:'&&['localhost','127.0.0.1','[::1]'].includes(u.hostname)))fail('BAD_ADDRESS')
 return u.origin
}
const scope=row=>({id:row.repoId,url:row.url,name:row.name,dirs:row.includeDirs??[],branches:row.branches.map(b=>b.name)})
function scoped(rows,grants){
 return rows.flatMap(row=>{
  const grant=grants.find(g=>g.id===row.repoId&&g.url===row.url&&g.name===row.name)
  if(!grant)return []
  const dirs=row.includeDirs??[]
  const includeDirs=!dirs.length?grant.dirs:!grant.dirs.length?dirs:[...new Set(dirs.flatMap(d=>grant.dirs.flatMap(g=>
   g===d||g.startsWith(d+'/')?[g]:d.startsWith(g+'/')?[d]:[])))]
  if(grant.dirs.length&&dirs.length&&!includeDirs.length)return []
  const branches=row.branches.filter(b=>grant.branches.includes(b.name))
  return branches.length?[{...row,includeDirs,branches}]:[]
 })
}
export function mcp({root,port,allowed,catalog,execute}){
 const db=new DatabaseSync(join(root,'mcp.sqlite'))
 db.exec(`CREATE TABLE IF NOT EXISTS settings(id INTEGER PRIMARY KEY,origin TEXT);
 CREATE TABLE IF NOT EXISTS grants(
 id TEXT PRIMARY KEY,owner TEXT,client TEXT,name TEXT,scope TEXT,rpm INTEGER,parallel INTEGER,
 digest TEXT UNIQUE,invite TEXT UNIQUE,until INTEGER,revoked INTEGER DEFAULT 0,
 initialized INTEGER,discovered INTEGER,last INTEGER,tool TEXT,
 calls INTEGER DEFAULT 0,errors INTEGER DEFAULT 0,limited INTEGER DEFAULT 0);
 CREATE TABLE IF NOT EXISTS hits(id TEXT,at INTEGER);
 CREATE INDEX IF NOT EXISTS hits_time ON hits(at);
 CREATE INDEX IF NOT EXISTS hits_key ON hits(id,at);`)
 const sql=s=>db.prepare(s)
 const active=new Map()
 const origin=()=>sql('SELECT origin FROM settings WHERE id=1').get()?.origin??'http://localhost:'+port
 const access=owner=>allowed(owner,'read')&&allowed(owner,'mcp')
 async function manage(user,a){
  if(!access(user.id))fail('PERMISSION')
  if(a.op==='settings'&&!user.admin)fail('PERMISSION')
  if(a.op==='domain'){
   if(!user.admin)fail('PERMISSION')
   if(a.origin===null)sql('DELETE FROM settings').run()
   else sql('INSERT OR REPLACE INTO settings VALUES(1,?)').run(endpoint(a.origin))
   sql('UPDATE grants SET invite=NULL,until=NULL').run()
  }
  if(['domain','settings'].includes(a.op))return {origin:origin()}
  if(!['codex','claude'].includes(a.client))fail('BAD_FRAME')
  const repoRows=await catalog(user.id)
  const lookup=()=>sql('SELECT * FROM grants WHERE owner=? AND client=? AND id=?').get(user.id,a.client,a.id??'')
  let issued
  if(a.op!=='list'){
   const old=lookup()
   if(a.op!=='create'&&!old)fail('STALE')
   if(old?.revoked&&a.op!=='delete')fail('REVOKED')
   if(a.op==='delete'){
    sql('DELETE FROM grants WHERE id=?').run(old.id)
    sql('DELETE FROM hits WHERE id=?').run(old.id)
   }else if(a.op==='revoke'){
    sql('UPDATE grants SET revoked=1,digest=NULL,invite=NULL WHERE id=?').run(old.id)
   }else if(a.op==='issue'||a.op==='rotate'){
    if(Boolean(old.digest)!==(a.op==='rotate'))fail('STALE')
    const code=secret()
    sql('UPDATE grants SET invite=?,until=? WHERE id=?').run(hash(code),Date.now()+600000,old.id)
    issued={code,id:old.id}
   }else if(['create','edit'].includes(a.op)){
    const {rpm,parallel}=a
    if(typeof a.name!=='string'||!a.name.trim()||a.name.length>80||!Array.isArray(a.ids)||
     ![rpm,parallel].every(n=>Number.isSafeInteger(n)&&n>=0))fail('BAD_FRAME')
    const repos=repoRows.filter(r=>a.ids.includes(r.repoId)).map(scope)
    if(!repos.length||repos.length!==a.ids.length)fail('STALE')
    const data=JSON.stringify(repos)
    if(a.op==='edit')sql('UPDATE grants SET name=?,scope=?,rpm=?,parallel=? WHERE id=?').run(a.name.trim(),data,rpm,parallel,old.id)
    else{
     const id=secret(),code=secret()
     sql('INSERT INTO grants(id,owner,client,name,scope,rpm,parallel,invite,until) VALUES(?,?,?,?,?,?,?,?,?)')
      .run(id,user.id,a.client,a.name.trim(),data,rpm,parallel,hash(code),Date.now()+600000)
     issued={id,code}
    }
   }else fail('BAD_FRAME')
  }
  const keys=sql('SELECT id,name,scope,rpm,parallel,revoked,initialized,discovered,last,tool,calls,errors,limited,digest IS NOT NULL AS configured,invite IS NOT NULL AND until>? AS pending FROM grants WHERE owner=? AND client=? ORDER BY rowid DESC')
   .all(Date.now(),user.id,a.client).map(({scope,...r})=>({...r,scope:JSON.parse(scope)}))
  return {origin:origin(),repositories:repoRows.map(scope),keys,issued}
 }
 async function serve(req,res){
  function end(status,data){res.statusCode=status;res.end(data?JSON.stringify(data):undefined)}
  if(req.method!=='POST'){res.setHeader('Allow','POST');return end(405)}
  if(req.headers.origin&&req.headers.origin!==origin())return end(403)
  const bearer=/^Bearer ([a-f0-9]{64})$/.exec(req.headers.authorization??'')?.[1]
  if(!bearer)return end(401)
  const enroll=req.url==='/mcp/enroll'
  const credential=hash(bearer)
  const row=sql('SELECT * FROM grants WHERE revoked=0 AND '+(enroll?'invite':'digest')+'=?').get(credential)
  if(!row||!access(row.owner))return end(401)
  const now=Date.now()
  if(enroll){
   if(now>=row.until)return end(401)
   const key=secret()
   sql('UPDATE grants SET digest=?,invite=NULL,until=NULL,initialized=NULL,discovered=NULL WHERE id=?').run(hash(key),row.id)
   return end(200,{token:key})
  }
  const chunks=[]
  let size=0
  for await(const chunk of req){size+=chunk.length;if(size>65536)return end(413);chunks.push(chunk)}
  const valid=()=>access(row.owner)&&sql('SELECT 1 FROM grants WHERE digest=? AND scope=?').get(credential,row.scope)
  if(!valid())return end(401)
  let message
  try{message=JSON.parse(Buffer.concat(chunks).toString())}catch{return end(400)}
  if(message?.jsonrpc!=='2.0'||typeof message.method!=='string')return end(400)
  const {id,method,params={}}=message
  const respond=result=>end(200,{jsonrpc:'2.0',id,result})
  const error=(code,message)=>end(200,{jsonrpc:'2.0',id,error:{code,message}})
  if(method.startsWith('notifications/')&&id===undefined)return end(202)
  if(typeof id!=='string'&&!Number.isSafeInteger(id))return end(400)
  if(method==='initialize'){
   sql('UPDATE grants SET initialized=? WHERE id=?').run(now,row.id)
   return respond({protocolVersion:['2024-11-05','2025-03-26','2025-06-18','2025-11-25'].includes(params?.protocolVersion)?params.protocolVersion:'2025-11-25',capabilities:{tools:{}},serverInfo:{name:'TriAI',version:'0.1.0'}})
  }
  if(method==='ping')return respond({})
  if(!row.initialized)return error(-32002,'Initialize first')
  if(method==='tools/list'){
   sql('UPDATE grants SET discovered=? WHERE id=?').run(now,row.id)
   return respond({tools})
  }
  if(method!=='tools/call')return error(-32601,'Method not found')
  const selected=tools.find(t=>t.name===params?.name)
  if(!selected)return error(-32602,'Unknown tool')
  const count=active.get(row.id)??0
  sql('DELETE FROM hits WHERE at<=?').run(now-60000)
  const recent=sql('SELECT COUNT(*) AS n,MIN(at) AS start FROM hits WHERE id=?').get(row.id)
  if(row.rpm&&recent.n>=row.rpm||row.parallel&&count>=row.parallel){
   sql('UPDATE grants SET limited=limited+1 WHERE id=?').run(row.id)
   res.setHeader('Retry-After',String(row.rpm&&recent.n>=row.rpm?Math.max(1,Math.ceil((recent.start+60000-now)/1000)):1))
   return end(429,{error:'RATE'})
  }
  sql('INSERT INTO hits VALUES(?,?)').run(row.id,now)
  active.set(row.id,count+1)
  sql('UPDATE grants SET calls=calls+1,last=?,tool=? WHERE id=?').run(now,selected.name,row.id)
  try{
   const rows=scoped(await catalog(row.owner),JSON.parse(row.scope))
   const args=params.arguments??{}
   const {required,properties}=selected.inputSchema
   if(required.some(k=>!Object.hasOwn(args,k))||Object.keys(args).some(k=>!Object.hasOwn(properties,k)||
     (properties[k]===integer?!Number.isSafeInteger(args[k])||args[k]<1:typeof args[k]!=='string')))fail('BAD_FRAME')
   const result=await execute(row.owner,selected.name.slice(6),args,rows)
   if(!valid())return end(403)
   return respond({content:[{type:'text',text:JSON.stringify(result)}]})
  }catch{
   sql('UPDATE grants SET errors=errors+1 WHERE id=?').run(row.id)
   return respond({isError:true,content:[{type:'text',text:'无法读取，请检查仓库授权、版本和查询参数。'}]})
  }finally{
   const n=active.get(row.id)-1
   if(n)active.set(row.id,n);else active.delete(row.id)
  }
 }
 return {manage,serve}
}
