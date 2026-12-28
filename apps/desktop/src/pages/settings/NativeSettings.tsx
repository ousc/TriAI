import {useSyncExternalStore} from 'react'
import {Plug,ShieldCheck} from 'lucide-react'
import type {Context} from '../../api/contracts'
import type {nativeSession} from '../../api/native'
import {Notice} from '../../ui/Controls'
import {LocalSettings,Revoke} from './SettingsPage'

// Render the negotiated window capabilities, not a fictional service-wide
// grant. No status RPC, token display or localStorage authorization bit.
export function NativeSettings({session,context}:{
  session:ReturnType<typeof nativeSession>;context?:Context
}){
  const {workspace,generation,management,settings}=session
  const active=useSyncExternalStore(listener=>{
    management?.grant.addEventListener('abort',listener)
    return ()=>management?.grant.removeEventListener('abort',listener)
  },()=>!!management&&!management.grant.aborted&&management.workspace===workspace)
  if(session.status()!=='connected'||context&&context.workspace!==workspace)
    return <Notice tone="error">工作区授权不可用</Notice>
  const sources=new Set(settings.sources)
  if(active&&management?.source)sources.add('调用原文')
  if(active&&management?.search)sources.add('检索片段')
  return <div className="aux settings">
    <LocalSettings/>
    <div className="aux-split">
      <section className="aux-card">
        <h2><Plug aria-hidden/>服务连接</h2>
        <dl>
          <dt>本机服务</dt><dd className="settings-connected">已连接</dd>
          <dt>工作区</dt><dd><bdi>{workspace}</bdi></dd>
          <dt>发布</dt><dd><bdi>{context?.release??'尚未发布'}</bdi></dd>
          {context&&<><dt>规则</dt><dd>{context.rule_version}</dd></>}
        </dl>
      </section>
      <section className="aux-card">
        <h2><ShieldCheck aria-hidden/>工作区授权</h2>
        <dl>
          <dt>当前窗口</dt><dd>允许查询</dd>
          <dt>仓库管理</dt><dd>{active?management?.repositories.join('、'):'未授权'}</dd>
          <dt>原文范围</dt><dd>{sources.size?[...sources].join('、'):'未授权'}</dd>
        </dl>
        {settings.revoke&&<Revoke key={JSON.stringify([workspace,generation,context?.release])}
          run={settings.revoke} workspace={workspace} windowOnly/>}
      </section>
    </div>
  </div>
}
