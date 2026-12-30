// Exact endpoints from approved commit indexes. Matching an ABI or IPC
// signature yields a navigation candidate only, never a runtime observation.
import {authorizedNavigation} from './dev-source.mjs'
import {ffiLinks} from './dev-ffi.mjs'
import {ipcLinks} from './dev-ipc.mjs'

export async function crossNavigation(session,active,{branch,commit,path},entries,{descriptor,validPath,end,limit}){
 const snapshot=session.local
 const links=[]
 let partial=false
 const focus=descriptor(active,{name:branch,commit})
 const records=await authorizedNavigation(session,focus)
 const file=records?.get(path)
 if(!file||(!file.ffi?.length&&!file.ipc?.length))return {links,partial}
 const seen=new Set()
 const languages=[['FFI',ffiLinks,'ffi'],['IPC',ipcLinks,'ipc']]
 const ordered=[active,...entries.filter(entry=>entry!==active)]
 outer:for(const entry of ordered){
  for(const pin of entry===active?[{name:branch,commit}]:entry.item.branches){
   if(session.local!==snapshot)throw Error('STALE')
   if(Date.now()>=end||links.length>=limit){partial=true;break outer}
   const remote=descriptor(entry,pin)
   let other
   try{other=entry===active?records:await authorizedNavigation(session,remote)}
   catch{partial=true;continue}
   if(!other){partial=true;continue}
   for(const [otherPath,row] of other.linked?.()??other){
    if(Date.now()>=end){partial=true;break outer}
    if((entry===active&&otherPath===path)||!validPath(otherPath))continue
    for(const [kind,match,field] of languages){
     if(!file[field]?.length||!row[field]?.length)continue
     for(const {direction,symbol,line,sourceLine} of match(file,row)){
      if(Date.now()>=end||links.length>=limit){partial=true;break outer}
      if(!Number.isSafeInteger(line)||line<1||!Number.isSafeInteger(sourceLine)||sourceLine<1||
         !['incoming','outgoing'].includes(direction)||typeof symbol!=='string'||!symbol)continue
      const id=JSON.stringify([entry.hash,pin.name,pin.commit,otherPath,direction,kind,symbol,line,sourceLine])
      if(seen.has(id))continue
      seen.add(id)
      links.push({...remote,path:otherPath,direction,kind,symbol,line,sourceLine,resolved:true,evidence:'candidate'})
     }
    }
   }
  }
 }
 if(session.local!==snapshot)throw Error('STALE')
 return {links,partial}
}
