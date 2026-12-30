// Layout adapted from @jahed's Sign In. Marks from primer/octicons
// mark-github-24 and GitCode's official gt-gitcode-logo SVG sprite.
import {Loading} from './Loading'
import {lazy,Suspense,useEffect,useRef,useState} from 'react'
import {Eye,EyeOff} from 'lucide-react'
import {Account,api,logout,type User} from '../../web/UserSettings'
import github from './github.svg'
import gitcode from './gitcode.svg'
import image from './sign-in.jpg'
import './sign-in.css'

const Workspace=lazy(()=>import('../../browser-dev/Workspace').then(m=>({default:m.BrowserWorkspace})))
type Reply={user?:User;first?:boolean;register?:boolean;platform?:string;url?:string;code?:string;interval?:number;pending?:boolean}
const errors:Record<string,string>={IO:'服务器未能连接授权平台，请稍后重试',CLIENT:'OAuth 应用配置无效，请联系管理员',BAD_LOGIN:'账号或密码错误',INVALID_CODE:'安装验证码不正确',ACCOUNT_EXISTS:'账号已存在',INVALID_ACCOUNT:'账号须为 3–48 位字母、数字、点、横线或下划线',WEAK_PASSWORD:'密码至少 10 位',DISABLED:'账号已停用',EXPIRED:'认证已过期，请重新登录',DENIED:'未获得授权',ADMIN_REQUIRED:'请先创建管理员'}
export function SignInPage(){
 const [state,set]=useState<Reply>()
 const [busy,wait]=useState(false)
 const [error,warn]=useState('')
 const [visible,show]=useState(false)
 const user=state?.user
 const register=state?.register||state?.first
 const started=useRef(false)
 const deviceTab=useRef<Window|null>(null)
 async function send(args:{op:string;provider?:string;[key:string]:unknown}){
  wait(true);warn('')
  try{
   const next=await api<Reply>('auth',args)
   if(args.op==='begin'&&args.provider==='gitcode'&&next.url){
    const target=new URL(next.url)
    if(target.origin!=='https://gitcode.com'||target.pathname!=='/oauth/authorize')throw Error('CLIENT')
    try{sessionStorage.setItem('triai.signin.return',location.hash)}catch{/* Sign-in still works without storage. */}
    location.assign(next.url)
    return
   }
   if(next.user||next.register)deviceTab.current?.close()
   if(next.user)document.documentElement.dataset.account=next.user.id
   if(!next.pending)set(next)
   else set(previous=>({...previous,pending:true,interval:next.interval}))
  }catch(e){
   warn(errors[(e as Error).message]??'连接失败，请重试')
   if(state?.url||args.op==='poll')set({})
  }finally{wait(false)}
 }
 useEffect(()=>{
  if(started.current)return
  started.current=true
  const callback=new URLSearchParams(location.search).get('oauth')
  if(callback==='signin'||callback==='hosting'){
   let hash=''
   if(callback==='signin')try{
    const saved=sessionStorage.getItem('triai.signin.return')
    sessionStorage.removeItem('triai.signin.return')
    if(saved?.startsWith('#/'))hash=saved
   }catch{/* Fall back to the workspace home. */}
   history.replaceState(null,'',location.pathname+hash)
  }
  if(callback==='hosting')window.close()
  void send({op:callback==='signin'?'poll':'status'})
 },[])
 useEffect(()=>{
  if(!(state?.pending||state?.url)||busy)return
  const timer=setTimeout(()=>void send({op:'poll'}),(state.interval??3)*1000)
  return ()=>clearTimeout(timer)
 },[state,busy])
 useEffect(()=>{
  if(!user)return
  const timer=setTimeout(()=>location.reload(),Math.max(0,user.expires-Date.now()))
  const check=async()=>{
   if(document.hidden)return
   const r=await api<Reply>('auth',{op:'status'}).catch(()=>undefined)
   if(r&&JSON.stringify(r.user)!==JSON.stringify(user))location.reload()
  }
  document.addEventListener('visibilitychange',check)
  const interval=setInterval(check,60000)
  return ()=>{clearTimeout(timer);clearInterval(interval);document.removeEventListener('visibilitychange',check)}
 },[user])
 if(user&&user.rights.includes('read'))return <Account.Provider value={user}><Suspense fallback={<Loading screen title="正在打开工作区…"/>}><Workspace/></Suspense></Account.Provider>
 if((!state||state.pending&&!state.url)&&!error)return <Loading screen title="正在连接 TriAI…"/>
 return <div className="tri-sign">
  <section><div className="tri-form">
   <h1>{state?.first?'创建管理员':register?'设置账号和密码':'登录 TriAI'}</h1>
   <p>{state?.first?'请使用服务器安装目录中的验证码完成首次设置。':state?.platform?'已认证 '+state.platform:user?'当前账号暂无读取权限。':'登录后继续访问你的知识库。'}</p>
   {user?<button onClick={()=>void logout()}>退出登录</button>:state?.url?<div className="tri-flow">
    {state.code&&<strong>{state.code}</strong>}
    <a href={state.url} target="_blank" rel="noopener noreferrer" onClick={e=>{
     if(!state.code)return
     const tab=window.open('about:blank','_blank')
     if(tab){e.preventDefault();tab.opener=null;deviceTab.current=tab;tab.location.replace(state.url!)}
    }}>前往平台完成认证 ↗</a>
    <button onClick={()=>location.reload()}>取消</button>
   </div>:<>
    <form onSubmit={e=>{
     e.preventDefault()
     const args=Object.fromEntries(new FormData(e.currentTarget))
     if(register&&args.password!==args.repeat){warn('两次密码不一致');return}
     void send({op:register?'register':'login',name:args.name,password:args.password,code:args.code})
    }}>
     {state?.first&&<label>安装验证码<input required name="code" autoComplete="off" placeholder="输入 admin-code 文件中的验证码"/></label>}
     <label>账号<input name="name" required autoComplete="username" placeholder="输入账号"/></label>
     <label>密码<span><input name="password" type={visible?'text':'password'} required autoComplete={register?'new-password':'current-password'} placeholder={register?'至少 10 位':'输入密码'}/>
      <button type="button" aria-label="切换密码可见性" onClick={()=>show(!visible)}>{visible?<EyeOff/>:<Eye/>}</button></span></label>
     {register&&<label>确认密码<input type={visible?'text':'password'} name="repeat" autoComplete="new-password" required/></label>}
     <button className="tri-primary" disabled={busy}>{register?'创建账号并登录':'登录'}</button>
    </form>
    {state&&!register&&<>
     <div className="tri-or">或使用以下方式登录</div>
     <div className="tri-sign-providers">{[['GitHub',github],['GitCode',gitcode]].map(([name,icon])=>
      <button disabled={busy} key={name} onClick={()=>void send({op:'begin',provider:name.toLowerCase()})}><img src={icon} alt=""/>{name}</button>)}</div>
     <small>首次登录请通过 GitHub 或 GitCode 认证注册</small>
    </>}
   </>}
   {error&&<p role="alert">{error} {!state&&<button onClick={()=>location.reload()}>重试</button>}</p>}
  </div></section>
  <aside style={{backgroundImage:'url('+image+')'}}/>
 </div>
}
