export type Paint={end:number;blocked:boolean;color:string}
type Receive=(rows?:Paint[][])=>void
let worker:Worker|undefined
let serial=0
const pending=new Map<number,Receive>()
export function warmPaint(){
 if(worker||typeof Worker==='undefined')return
 try{
  const current=new Worker(new URL('./paint.worker.ts',import.meta.url),{type:'module'})
  worker=current
  current.onmessage=({data})=>{
   const receive=pending.get(data.id)
   pending.delete(data.id)
   receive?.(data.rows)
  }
  current.onerror=current.onmessageerror=()=>{
   if(worker!==current)return
   current.terminate()
   worker=undefined
   const jobs=[...pending.values()]
   pending.clear()
   for(const receive of jobs)receive()
  }
 }catch{worker=undefined}
}
export function paintSource(name:string,lines:string[],receive:Receive){
 warmPaint()
 const current=worker
 if(!current){receive();return}
 const id=++serial
 pending.set(id,receive)
 current.postMessage({id,name,lines})
 return ()=>{if(pending.delete(id))current.postMessage({id,cancel:true})}
}
