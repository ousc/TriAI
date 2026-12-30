// Large trees retain only commit-bound file metadata. The inverted index is
// disposable. A hit is rechecked against the original content-addressed record.
import {DatabaseSync} from 'node:sqlite'
import {readFileSync,realpathSync,lstatSync} from 'node:fs'
import {rename,unlink} from 'node:fs/promises'
import {randomUUID,createHash} from 'node:crypto'
import {join} from 'node:path'
const hash=b=>createHash('sha256').update(b).digest('hex')
const token=name=>'n'+Buffer.from(name).toString('hex')
function check(ok){if(!ok)throw Error('INDEX_NOT_READY')}
export async function diskWriter(dir){
 const temp=join(dir,randomUUID()+'.sqlite')
 const db=new DatabaseSync(temp)
 db.exec("PRAGMA cache_size=-8192; PRAGMA temp_store=FILE; CREATE VIRTUAL TABLE hits USING fts5(names,content='',detail=none,columnsize=0); BEGIN")
 const insert=db.prepare('INSERT INTO hits(rowid,names) VALUES(?,?)')
 let count=0
 return {
  add(i,r){
   const names=new Set(r.items.map(it=>it.name))
   if(r.plan){
    for(const h of r.plan.heads)names.add(h.name)
    for(const row of r.plan.rows)for(const call of row.calls)if(!call.target)names.add(call.symbol)
   }
   insert.run(i+1,Array.from(names,token).join(' '))
   if(++count%512===0)db.exec('COMMIT; BEGIN')
   return [r.support,!!(r.ffi?.length||r.ipc?.length)]
  },
  async finish(id){
   db.exec('COMMIT; CREATE TABLE metadata(id TEXT)')
   db.prepare('INSERT INTO metadata VALUES(?)').run(id)
   db.close()
   await rename(temp,join(dir,id+'.sqlite'))
  },
  async abort(){if(db.isOpen)db.close();await unlink(temp).catch(()=>{})}
 }
}
export function diskView(dir,cache,data,key){
 const {entries,meta,reused,baseline}=data
 const id=hash(JSON.stringify([entries,meta]))
 const path=join(dir,id+'.sqlite')
 check(realpathSync(path)===path&&lstatSync(path).isFile())
 const db=new DatabaseSync(path,{readOnly:true})
 db.exec('PRAGMA cache_size=-4096; PRAGMA query_only=ON; PRAGMA trusted_schema=OFF')
 check(db.prepare('SELECT id FROM metadata').get()?.id===id)
 const find=()=>db.prepare('SELECT rowid FROM hits WHERE hits MATCH ? ORDER BY rowid')
 const positions=new Map()
 const summary={files:entries.length,syntax:0,text:0,binary:0,large:0,partial:0,reused}
 for(let i=0;i<entries.length;i++){
  const support=meta[i][0]
  check(['syntax','text','binary','large','partial'].includes(support))
  positions.set(entries[i][0],i)
  summary[support]++
 }
 check(positions.size===entries.length)
 let last,record
 function get(name){
  const i=positions.get(name)
  if(i===undefined)return
  if(i===last)return record
  const [,oid,sum,fixed]=entries[i],k=key(name,oid,fixed?data.recovery:data.version)
  const file=join(cache,k+'.json')
  check(realpathSync(file)===file&&lstatSync(file).size<=160*1024*1024)
  const raw=readFileSync(file),body=raw.subarray(65)
  check(raw.toString('ascii',0,64)===sum&&hash(body)===sum)
  const r=JSON.parse(body)
  check(r.key===k&&r.oid===oid)
  last=i;record=r
  return r
 }
 function* matches(name){
  const query=find()
  for(const text of [false,true])for(const {rowid} of query.iterate(token(name))){
   if((meta[rowid-1][0]==='text')!==text)continue
   const file=entries[rowid-1][0],r=get(file)
   for(let j=0;j<r.items.length;j++)if(r.items[j].name===name)yield [file,j]
  }
 }
 return {summary,baseline,size:entries.length,get,has:name=>positions.has(name),
  *planPaths(name){
   for(const {rowid} of find().iterate(token(name)))if(meta[rowid-1][0]!=='text')yield entries[rowid-1][0]
  },
  postings:{get:matches,has:name=>!matches(name).next().done},
  support:name=>meta[positions.get(name)]?.[0],
  *metadata(){for(const [name,i] of positions)yield [name,{oid:entries[i][1],support:meta[i][0]}]},
  *linked(){for(const [name,i] of positions)if(meta[i][1])yield [name,get(name)]},
  *[Symbol.iterator](){for(const name of positions.keys())yield [name,get(name)]}
 }
}

import {spawn} from 'node:child_process'
export function batchReader(cwd){
 const child=spawn('/usr/bin/git',['-c','core.hooksPath=/dev/null','cat-file','--batch'],{cwd,env:{PATH:'/usr/bin:/bin',GIT_ALLOW_PROTOCOL:'',GIT_NO_REPLACE_OBJECTS:'1',GIT_CONFIG_NOSYSTEM:'1',GIT_CONFIG_GLOBAL:'/dev/null',GIT_NO_LAZY_FETCH:'1'},stdio:['pipe','pipe','ignore']})
 child.stdin.on('error',()=>child.kill())
 child.on('error',()=>child.kill())
 const chunks=child.stdout[Symbol.asyncIterator]()
 let tail=Buffer.alloc(0),pending=Promise.resolve()
 async function take(n){
  const result=Buffer.allocUnsafe(n)
  for(let i=0;i<n;){
   if(!tail.length){const part=await chunks.next();check(!part.done);tail=part.value}
   const count=Math.min(n-i,tail.length)
   tail.copy(result,i,0,count);tail=tail.subarray(count);i+=count
  }
  return result
 }
 return {close:()=>child.stdin.end(),read:({oid,size})=>pending=pending.then(async()=>{
  const header=oid+' blob '+size+'\n'
  child.stdin.write(oid+'\n')
  check((await take(header.length)).toString()===header)
  const bytes=await take(size)
  check((await take(1))[0]===10)
  return bytes
 })}
}
