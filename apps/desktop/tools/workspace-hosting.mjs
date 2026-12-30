import {randomBytes,createCipheriv,createDecipheriv} from 'node:crypto'
import {existsSync,readFileSync,writeFileSync} from 'node:fs'
import {join} from 'node:path'

// One installation key, kept outside SQLite and knowledge exports. Production
// can supply it as a systemd credential. Never replace a missing decryption key.
export function hostingVault(db,dir){
 db.exec('CREATE TABLE IF NOT EXISTS hosting(owner TEXT,provider TEXT,mode TEXT,secret BLOB NOT NULL,PRIMARY KEY(owner,provider,mode))')
 const file=process.env.CREDENTIALS_DIRECTORY?join(process.env.CREDENTIALS_DIRECTORY,'hosting.key'):join(dir,'hosting.key')
 if(!process.env.CREDENTIALS_DIRECTORY&&!existsSync(file)&&!db.prepare('SELECT 1 FROM hosting LIMIT 1').get())
  writeFileSync(file,randomBytes(32),{flag:'wx',mode:0o600})
 const key=readFileSync(file)
 if(key.length!==32)throw Error('VAULT')
 function access(owner){
  return {
   read(provider){
    const result={}
    for(const {mode,secret} of db.prepare('SELECT mode,secret FROM hosting WHERE owner=? AND provider=?').all(owner,provider)){
     try{
      const decipher=createDecipheriv('aes-256-gcm',key,secret.subarray(0,12))
      decipher.setAAD(Buffer.from(JSON.stringify([owner,provider,mode])))
      decipher.setAuthTag(secret.subarray(12,28))
      const {login,token}=JSON.parse(Buffer.concat([decipher.update(secret.subarray(28)),decipher.final()]).toString())
      result[mode]=token
      result[mode+'Login']=login
     }catch{throw Error('VAULT')}
    }
    return result
   },
   save(provider,mode,token,login){
    if(!token)return db.prepare('DELETE FROM hosting WHERE owner=? AND provider=? AND mode=?').run(owner,provider,mode)
    const iv=randomBytes(12)
    const cipher=createCipheriv('aes-256-gcm',key,iv)
    cipher.setAAD(Buffer.from(JSON.stringify([owner,provider,mode])))
    const data=Buffer.concat([cipher.update(JSON.stringify({login,token})),cipher.final()])
    db.prepare('INSERT OR REPLACE INTO hosting VALUES(?,?,?,?)').run(owner,provider,mode,Buffer.concat([iv,cipher.getAuthTag(),data]))
   }
  }
 }
 return access
}
