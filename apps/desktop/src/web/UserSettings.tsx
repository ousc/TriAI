import {useState,createContext,useContext} from 'react'
import {Users} from 'lucide-react'
import {Button} from '@/preview/ui/button'

export type User={id:string;name:string;platform?:string;admin:boolean;enabled:boolean;rights:string[];expires:number}
export const Account=createContext<User|null>(null)
export async function api<T>(endpoint:string,args:object):Promise<T>{
 const r=await fetch('/__triai/'+endpoint,{method:'POST',headers:{'Content-Type':'application/json','x-triai-dev':'1'},body:JSON.stringify(args)})
 const data=await r.json()
 if(!r.ok||data.error)throw Error(data.error||'UNAVAILABLE')
 return data.result
}
export async function logout(){
 await api('auth',{op:'logout'})
 location.reload()
}
const rights={read:'读取知识库',ai:'使用 AI',mcp:'MCP 接入',index:'生成索引',sync:'同步计划',add:'添加仓库',remove:'删除仓库',hosting:'代码托管',storage:'缓存目录',export:'导出知识库'}
export function UserSettings(){
 const user=useContext(Account)
 const [rows,set]=useState<User[]>()
 const [error,warn]=useState('')
 const [busy,wait]=useState(false)
 if(!user)return null
 async function update(row?:User){
  wait(true);warn('')
  try{set(await api<User[]>('users',row?{op:'save',id:row.id,enabled:row.enabled,rights:row.rights}:{op:'list'}))}
  catch{warn('无法更新用户，请检查管理权限并重试')}
  finally{wait(false)}
 }
 return <section className="aux-card">
  <h2><Users/>{user.admin?'用户管理':'当前账号'}</h2>
  <div className="preferences-row"><span>{user.name}<small>{user.admin?'管理员':user.platform}</small></span>
   {user.admin&&<Button variant="outline" disabled={busy} onClick={()=>rows?set(undefined):void update()}>{rows?'收起':'管理权限'}</Button>}
   <Button variant="outline" onClick={()=>void logout()}>退出登录</Button>
  </div>
  {error&&<p role="alert">{error}</p>}
  {rows?.map(row=><fieldset disabled={busy||row.admin} key={row.id} className="border-t py-4">
   <legend>{row.name} · {row.admin?'管理员':row.platform}</legend>
   <div className="flex flex-wrap gap-4">
    <label><input type="checkbox" checked={row.enabled} onChange={()=>void update({...row,enabled:!row.enabled})}/> 启用账号</label>
    {Object.entries(rights).map(([id,name])=><label key={id}>
     <input type="checkbox" checked={row.rights.includes(id)} onChange={e=>void update({...row,rights:e.target.checked?[...row.rights,id]:row.rights.filter(r=>r!==id)})}/> {name}
    </label>)}
   </div>
  </fieldset>)}
 </section>
}
