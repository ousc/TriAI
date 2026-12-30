import ParticleButton from '@/components/kokonutui/particle-button'
import EmptyState from '@/components/kokonutui/empty-state'
import {Dialog,DialogContent,DialogTitle,DialogDescription} from '@/preview/ui/dialog'
import {Switch} from '@/preview/ui/switch'
import {Input} from '@/preview/ui/input'
import './users.css'
import {useEffect,useState,createContext,useContext} from 'react'
import {Users,UserRound,Search,ShieldCheck,Settings2,RefreshCw,BookOpen,FolderGit2,Plug} from 'lucide-react'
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
export function CurrentAccount(){
 const user=useContext(Account)
 if(!user)return null
 return <section className="aux-card">
  <h2><UserRound/>当前账号</h2>
  <div className="preferences-row"><span>{user.name}<small>{user.admin?'管理员':user.platform}</small></span>
   <Button variant="outline" onClick={()=>void logout()}>退出登录</Button>
  </div>
 </section>
}

export function UserSettings(){
 const user=useContext(Account)
 if(!user?.admin)return null
 return <UserList key={user.id} me={user.id}/>
}

type Member=Omit<User,'expires'>&{memberRights:string[];version:string}
const groups=[
 ['知识库',BookOpen,['read','export','ai','mcp']],
 ['仓库与索引',FolderGit2,['add','remove','index','sync']],
 ['服务配置',Plug,['hosting','storage']],
] as const

function UserList({me}:{me:string}){
 const [rows,set]=useState<Member[]>([])
 const [query,search]=useState('')
 const [filter,select]=useState('全部')
 const [edited,edit]=useState<Member>()
 const [busy,wait]=useState(true)
 const [error,warn]=useState('')
 async function load(){
  wait(true);warn('')
  try{set(await api<Member[]>('users',{op:'list'}))}
  catch{warn('用户列表读取失败，请刷新重试。')}
  finally{wait(false)}
 }
 useEffect(()=>{void load()},[])
 const visible=rows.filter(u=>(filter==='全部'||(filter==='管理员'?u.admin:!u.enabled))&&
  [u.name,u.platform].some(s=>s?.toLowerCase().includes(query.trim().toLowerCase())))
 return <section className="aux-card team-panel">
  <h2><Users/>用户管理<span className="grow"/><Button size="icon-sm" variant="ghost" aria-label="刷新用户列表" disabled={busy} onClick={()=>void load()}><RefreshCw/></Button></h2>
  <div className="team-toolbar">
   <div role="group" aria-label="筛选用户">{['全部','管理员','已停用'].map((label,i)=>
    <button key={label} aria-pressed={filter===label} onClick={()=>select(label)}>{label} <span>{i===0?rows.length:rows.filter(u=>i===1?u.admin:!u.enabled).length}</span></button>)}</div>
   <label><Search size={15}/><Input aria-label="搜索用户" placeholder="搜索账号或平台用户名" value={query} onChange={e=>search(e.target.value)}/></label>
  </div>
  {error?<p role="alert">{error}</p>:busy?<p role="status">正在读取用户…</p>:!visible.length?
   <EmptyState title="没有匹配的账号" description="试试其他用户名或筛选条件" className="min-h-60 border-0 bg-transparent"/>:
   <div className="team-scroll"><table>
    <thead><tr><th>账号</th><th>角色</th><th>状态</th><th>操作</th></tr></thead>
    <tbody>{visible.map(row=><tr key={row.id}>
     <td><div className="team-person"><b aria-hidden>{Array.from(row.name)[0].toUpperCase()}</b>
      <div><strong>{row.name}</strong>{row.id===me&&<em>我</em>}<small>{row.platform||'本地账号'}</small></div></div></td>
     <td>{row.admin?<span className="team-admin"><ShieldCheck size={14}/>管理员</span>:'成员'}</td>
     <td><span className="team-state" data-enabled={row.enabled}>{row.enabled?'正常':'已停用'}</span></td>
     <td>{row.id===me?'—':<Button variant="outline" size="sm" onClick={()=>edit(row)}><Settings2/>管理</Button>}</td>
    </tr>)}</tbody>
   </table></div>}
  {edited&&<Editor row={edited} close={()=>edit(undefined)} saved={result=>{set(result);edit(undefined)}}/>}
 </section>
}

function Editor({row,close,saved}:{row:Member;close:()=>void;saved:(rows:Member[])=>void}){
 const [admin,role]=useState(row.admin)
 const [enabled,enable]=useState(row.enabled)
 const [grants,grant]=useState(row.memberRights)
 const [pending,wait]=useState(false)
 const [error,warn]=useState('')
 const changed=admin!==row.admin||enabled!==row.enabled||(!admin&&
  (grants.length!==row.memberRights.length||grants.some(key=>!row.memberRights.includes(key))))
 async function save(){
  wait(true);warn('')
  try{saved(await api<Member[]>('users',{op:'save',id:row.id,version:row.version,enabled,admin,rights:grants}))}
  catch(e){
   warn((e as Error).message==='STALE'?'账号已被修改，请关闭并刷新列表后再编辑。':'保存失败，请检查管理员权限后重试。')
   wait(false);throw e
  }
 }
 return <Dialog open onOpenChange={v=>{if(!v&&!pending)close()}}>
  <DialogContent className="team-editor sm:max-w-lg" showCloseButton={!pending}>
   <div><DialogTitle>管理账号 · {row.name}</DialogTitle><DialogDescription>{row.platform||'本地账号'}</DialogDescription></div>
   <div className="team-options">
    <label>启用账号<Switch checked={enabled} disabled={pending} onCheckedChange={enable}/></label>
    <label>管理员<Switch checked={admin} disabled={pending||(!enabled&&!admin)} onCheckedChange={role}/></label>
    {admin?<p>管理员拥有全部权限，可以管理其他账号和系统配置。</p>:groups.map(([title,Icon,keys])=>
     <fieldset key={title} disabled={pending}><legend><Icon size={15}/>{title}</legend>
      <div>{keys.map(id=><label key={id}>{rights[id]}<Switch size="sm" checked={grants.includes(id)}
       disabled={pending||(id!=='read'&&!grants.includes('read'))}
       onCheckedChange={on=>grant(prev=>on?[...prev,id]:prev.filter(r=>r!==id))}/></label>)}</div>
     </fieldset>)}
    {!admin&&!grants.includes('read')&&<p>未开启读取知识库，其余权限暂不生效。</p>}
    {(!enabled||admin!==row.admin)&&<p role="status">{!enabled?'停用后将退出所有会话，无法再登录。':'更改角色后，该用户需要重新登录。'}</p>}
    {error&&<p role="alert">{error}</p>}
   </div>
   <footer><Button variant="outline" disabled={pending} onClick={close}>取消</Button>
    <ParticleButton disabled={!changed||(!enabled&&admin&&!row.admin)} particles={false} onClick={save} pendingLabel="保存中" successLabel="已保存" errorLabel="重试">
     {!enabled&&row.enabled?'停用账号':admin!==row.admin?admin?'设为管理员':'取消管理员':'保存修改'}
    </ParticleButton></footer>
  </DialogContent>
 </Dialog>
}
