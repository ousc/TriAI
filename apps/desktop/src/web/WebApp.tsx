import {Loading} from '../components/ui/Loading'
import {OpenArchitecture} from '../pages/architecture/OpenArchitecture'
import {lazy,Suspense} from 'react'
import {RemoteSettings,useRemote} from '../pages/settings/Remote'
import {TriMark} from '../ui/brand/TriMark'
import {ClientDownload} from '../ui/layout/ClientDownload'
import './frame.css'
import './web.css'
const App=lazy(()=>import('../App').then(module=>({default:module.App})))

export function WebApp(){
  return <SessionEntry/>
}

function SessionEntry(){
  const remote=useRemote()
  const offline=import.meta.env.VITE_TRIAI_OFFLINE==='1'
  if(remote)return <Suspense fallback={<Loading screen title="正在加载工作区…"/>}><App key={remote.generation} native={remote.session}/></Suspense>
  return <main className="web-login" aria-label="TriAI">
    <div>
      <h1><TriMark/>TriAI</h1>
      {!offline&&<RemoteSettings/>}
      {offline&&<div className="web-offline" data-standalone={offline}>
        <OpenArchitecture label="打开知识包"/>
        {offline&&<p>文件仅在本机读取</p>}
      </div>}
    </div>
    <footer><ClientDownload/></footer>
  </main>
}
