import {useContext,useEffect,useState} from 'react'
import {Button} from '@/preview/ui/button'
import {Input} from '@/preview/ui/input'
import {Brand} from '../pages/pulls/Accounts'
import {Account,api} from './UserSettings'

type Provider='github'|'gitcode'
type Clients=Record<Provider,string>
export function OAuthSettings(){
 const admin=useContext(Account)?.admin
 const [values,set]=useState<Clients>()
 const [pending,wait]=useState(false)
 const [notice,say]=useState('')
 async function update(provider?:Provider,client?:string|null){
  wait(true)
  try{
   const result=await api<Clients>('users',{op:'oauth',provider,client})
   set(prev=>provider&&prev?{...prev,[provider]:result[provider]}:result)
   say(provider?'设置已生效，下次授权时使用。':'')
  }catch{say('无法更新 OAuth 配置，请检查 Client ID 和管理员权限。')}
  finally{wait(false)}
 }
 useEffect(()=>{if(admin)void update()},[admin])
 if(!admin)return null
 return <section className="aux-card">
  <h2>第三方登录</h2>
  <small>用于网页登录及代码托管授权。只填写 Client ID。</small>
  {values&&(['gitcode','github'] as const).map(provider=><div key={provider}>
   <div className="preferences-row">
    <Brand id={provider}/>
    <Input aria-label={provider+' Client ID'} className="max-w-xs" autoComplete="off" spellCheck={false}
     disabled={pending} value={values[provider]} onChange={e=>{say('');set({...values,[provider]:e.target.value})}}/>
    <Button variant="outline" disabled={pending} onClick={()=>void update(provider,null)}>恢复默认</Button>
    <Button disabled={pending||!values[provider].trim()} onClick={()=>void update(provider,values[provider].trim())}>保存</Button>
   </div>
   <small>{provider==='gitcode'?'回调地址 '+location.origin+'/__triai/oauth/callback':'请在 GitHub OAuth App 中启用 Device Flow'}</small>
  </div>)}
  {notice&&<small role="status">{notice}</small>}
 </section>
}
