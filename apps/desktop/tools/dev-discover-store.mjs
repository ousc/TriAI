import {normalizeDirs} from './dev-scope.mjs'
// A pin set is an immutable publication. Incomplete rows survive a restart
// but become queryable only when the producer explicitly commits the set.
import {createHash} from 'node:crypto'
import {mkdirSync,lstatSync,openSync,closeSync} from 'node:fs'
import {join} from 'node:path'
import {DatabaseSync} from 'node:sqlite'

const valid=value=>{if(!value)throw Error('BAD_FRAME')}
const hash=value=>createHash('sha256').update(value).digest('hex')
const oid=/^(?:[a-f0-9]{40}|[a-f0-9]{64})$/
const positive=n=>Number.isSafeInteger(n)&&n>0
const label=s=>typeof s==='string'&&!!s.trim()&&!/[\p{Cc}]/u.test(s)
const pathOK=path=>label(path)&&!path.includes('\\')&&path.split('/').every(p=>p!=='.'&&p!=='..'&&p)
function manifest(pins){
  valid(Array.isArray(pins)&&pins.length)
  const refs=new Set()
  for(const {repo,commit} of pins){
    valid(label(repo)&&typeof commit==='string'&&oid.test(commit))
    refs.add(JSON.stringify([repo,commit]))
  }
  const scopes=pins.map(p=>[p.repo,p.commit,...normalizeDirs(p.includeDirs)]).filter(x=>x.length>2).map(x=>JSON.stringify(x)).sort()
  const text=JSON.stringify(scopes.length?[[...refs].sort(),scopes]:[...refs].sort())
  return {refs,text,id:hash(text)}
}
function endpoint(refs,{repo,commit,path,start,end,digest,excerpt}){
  valid(typeof repo==='string'&&typeof commit==='string'&&refs.has(JSON.stringify([repo,commit])))
  valid(pathOK(path)&&positive(start)&&positive(end)&&start<=end)
  valid(typeof digest==='string'&&/^[a-f0-9]{64}$/.test(digest)&&typeof excerpt==='string'&&!!excerpt.trim())
  return {repo,commit,path,start,end,digest,excerpt}
}
function record(refs,{from,to,kind,claim,status}){
  valid(label(kind)&&typeof claim==='string'&&!!claim.trim()&&(status==='candidate'||status==='verified'))
  return {from:endpoint(refs,from),to:endpoint(refs,to),kind,claim,status}
}
const schema=`
  CREATE TABLE IF NOT EXISTS judgements(
    identity TEXT PRIMARY KEY, result TEXT NOT NULL
  ) WITHOUT ROWID;
  CREATE TABLE IF NOT EXISTS batches(
    id TEXT PRIMARY KEY, pins TEXT NOT NULL, published INTEGER NOT NULL DEFAULT 0 CHECK(published IN (0,1))
  ) WITHOUT ROWID;
  CREATE TABLE IF NOT EXISTS evidence(
    batch TEXT NOT NULL REFERENCES batches(id), fingerprint TEXT NOT NULL,
    src_repo TEXT NOT NULL, src_path TEXT NOT NULL, src_first INTEGER NOT NULL, src_last INTEGER NOT NULL,
    dst_repo TEXT NOT NULL, dst_path TEXT NOT NULL, dst_first INTEGER NOT NULL, dst_last INTEGER NOT NULL,
    kind TEXT NOT NULL, status TEXT NOT NULL, payload TEXT NOT NULL,
    PRIMARY KEY(batch,fingerprint)
  ) WITHOUT ROWID;
  CREATE INDEX IF NOT EXISTS outgoing ON evidence(batch,src_repo,src_path,src_first,src_last);
  CREATE INDEX IF NOT EXISTS incoming ON evidence(batch,dst_repo,dst_path,dst_first,dst_last);
  CREATE INDEX IF NOT EXISTS totals ON evidence(batch,src_repo,dst_repo,kind,status);
`
function connect(file,readOnly){
  const db=new DatabaseSync(file,{readOnly})
  try{
    db.exec('PRAGMA busy_timeout=10000; PRAGMA trusted_schema=OFF; PRAGMA foreign_keys=ON')
    return db
  }catch(e){db.close();throw e}
}
function open(dir,{id,text}){
  mkdirSync(dir,{recursive:true,mode:0o700})
  valid(lstatSync(dir).isDirectory())
  const file=join(dir,'discovery-v1.sqlite')
  // Make sure the DB and its WAL are private even under a permissive umask.
  try{closeSync(openSync(file,'wx',0o600))}catch(e){
    if(e.code!=='EEXIST')throw e
    valid(lstatSync(file).isFile())
    const reader=connect(file,true)
    try{
      if(reader.prepare("SELECT 1 FROM sqlite_master WHERE type='table' AND name='batches'").get()&&
         reader.prepare('SELECT 1 FROM batches WHERE id=? AND pins=? AND published=1').get(id,text))
        return {db:reader,readOnly:true}
    }catch(e){reader.close();throw e}
    reader.close()
  }
  const db=connect(file,false)
  try{
    db.exec('PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL;')
    db.exec(schema)
    db.prepare('INSERT INTO batches(id,pins) VALUES (?,?) ON CONFLICT(id) DO NOTHING').run(id,text)
    valid(db.prepare('SELECT 1 FROM batches WHERE id=? AND pins=?').get(id,text))
    return {db,readOnly:false}
  }catch(e){db.close();throw e}
}

export function openStore(dir,pins){
  const snapshot=manifest(pins)
  const {id,refs}=snapshot
  const {db,readOnly}=open(dir,snapshot)
  let closed=false
  try{
    // Check publication in the same SQLite write as the insert. Another
    // producer cannot append a row after finish() has exposed this batch.
    const insert=readOnly?null:db.prepare(`INSERT INTO evidence
      SELECT id,?,?,?,?,?,?,?,?,?,?,?,? FROM batches WHERE id=? AND published=0
      ON CONFLICT(batch,fingerprint) DO NOTHING`)
    const existing=db.prepare('SELECT 1 FROM evidence WHERE batch=? AND fingerprint=?')
    const visible=db.prepare('SELECT published FROM batches WHERE id=?')
    function add(input){
      const row=record(refs,input)
      const {from:a,to:b,kind,status}=row
      const payload=JSON.stringify(row),fingerprint=hash(payload)
      if(insert?.run(fingerprint,a.repo,a.path,a.start,a.end,b.repo,b.path,b.start,b.end,kind,status,payload,id).changes)return true
      if(existing.get(id,fingerprint))return false
      throw Error('ALREADY_PUBLISHED')
    }
    function summary(){
      if(!visible.get(id).published){
        const pending=db.prepare('SELECT count(*) AS n FROM evidence WHERE batch=?').get(id).n
        return {published:false,total:0,pending,groups:[]}
      }
      const groups=db.prepare(`SELECT src_repo AS fromRepo,dst_repo AS toRepo,kind,status,count(*) AS count
        FROM evidence WHERE batch=? GROUP BY src_repo,dst_repo,kind,status ORDER BY src_repo,dst_repo,kind,status`).all(id)
      return {published:true,total:groups.reduce((n,row)=>n+row.count,0),pending:0,groups}
    }
    function finish(){
      if(!readOnly)db.prepare('UPDATE batches SET published=1 WHERE id=? AND published=0').run(id)
      return summary()
    }
    function query({repo,path,line,limit=100,offset=0}={}){
      valid((repo===undefined||label(repo))&&(path===undefined||pathOK(path))&&(line===undefined||positive(line)))
      valid(Number.isSafeInteger(limit)&&limit>=0&&Number.isSafeInteger(offset)&&offset>=0)
      if(!visible.get(id).published)return {items:[],total:0}
      const params=[id]
      const predicate=side=>{
        const parts=[]
        if(repo!==undefined){parts.push(side+'_repo=?');params.push(repo)}
        if(path!==undefined){parts.push(side+'_path=?');params.push(path)}
        if(line!==undefined){parts.push('? BETWEEN '+side+'_first AND '+side+'_last');params.push(line)}
        return '('+parts.join(' AND ')+')'
      }
      // All predicates must hold on the same endpoint. A self-edge is
      // returned once even when both endpoints match.
      let where=' WHERE batch=?'
      if(repo!==undefined||path!==undefined||line!==undefined)
        where+=' AND ('+predicate('src')+' OR '+predicate('dst')+')'
      const total=db.prepare('SELECT count(*) AS n FROM evidence'+where).get(...params).n
      const rows=db.prepare('SELECT payload FROM evidence'+where+' ORDER BY fingerprint LIMIT ? OFFSET ?')
        .all(...params,limit,offset)
      return {items:rows.map(r=>JSON.parse(r.payload)),total}
    }
    function close(){if(!closed){db.close();closed=true}}
    const readResult=readOnly?null:db.prepare('SELECT result FROM judgements WHERE identity=?')
    const saveResult=readOnly?null:db.prepare('INSERT INTO judgements VALUES(?,?) ON CONFLICT DO NOTHING')
    function judgement(key){
      const hit=readResult?.get(key)
      if(hit)return JSON.parse(hit.result)
    }
    function remember(key,result){
      const text=JSON.stringify(result)
      if(!saveResult?.run(key,text).changes&&readResult?.get(key)?.result!==text)throw Error('CONFLICT')
    }
    return {add,finish,query,summary,close,judgement,remember}
  }catch(e){db.close();throw e}
}
