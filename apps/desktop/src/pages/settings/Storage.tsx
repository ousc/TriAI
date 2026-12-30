import {useEffect,useState} from 'react'
import {FolderOpen,HardDrive,RotateCcw} from 'lucide-react'
import {Button} from '@/preview/ui/button'

type Location={path:string;custom:boolean}
type Operation='status'|'choose'|'reset'
type Bridge={invoke:<T>(command:string,args:object)=>Promise<T>}

async function storage(op:Operation,bridge?:Bridge):Promise<Location>{
  if(bridge)return bridge.invoke<Location>('triai_storage',{op})
  if(!import.meta.env.DEV||import.meta.env.MODE!=='browser')throw Error('UNAVAILABLE')
  const response=await fetch('/__triai/storage',{
    method:'POST',credentials:'same-origin',redirect:'error',cache:'no-store',
    headers:{'Content-Type':'application/json','x-triai-dev':'1'},
    body:JSON.stringify({op}),
  })
  const {result,error}=await response.json()
  if(typeof error==='string')throw Error(error)
  if(!response.ok||typeof result?.path!=='string'||!result.path||typeof result.custom!=='boolean')
    throw Error('UNAVAILABLE')
  return result
}

export function Storage(){
  const bridge=(window as Window & {__TAURI_INTERNALS__?:Bridge}).__TAURI_INTERNALS__
  return bridge||(import.meta.env.DEV&&import.meta.env.MODE==='browser')?<LocationSettings bridge={bridge}/>:null
}

function LocationSettings({bridge}:{bridge:Bridge|undefined}){
  const [location,show]=useState<Location>()
  const [busy,wait]=useState(true)
  const [error,fail]=useState('')
  useEffect(()=>{
    let live=true
    storage('status',bridge).then(value=>{
      if(live)show(value)
    }).catch(()=>{if(live)fail('无法读取缓存目录')}).finally(()=>{if(live)wait(false)})
    return ()=>{live=false}
  },[bridge])
  async function update(op:Operation){
    if(busy)return
    wait(true)
    fail('')
    try{show(await storage(op,bridge))}
    catch(e){
      const code=e instanceof Error?e.message:e
      if(code==='CANCELLED')return
      if(code==='INSIDE_REPOSITORY'||code==='STORE_INSIDE_REPOSITORY')fail('请选择 Git 仓库以外的目录')
      else if(code==='BUSY')fail('目录正在使用，请稍后重试')
      else fail(op==='status'?'无法读取缓存目录':'无法写入该目录，请检查访问权限')
    }finally{wait(false)}
  }
  return <section className="aux-card" aria-busy={busy}>
    <h2><HardDrive aria-hidden/>仓库缓存目录</h2>
    <div className="preferences-row">
      <span className="min-w-0 flex-1 basis-48">缓存目录
        {location&&<small><bdi className="[overflow-wrap:anywhere]">{location.path}</bdi></small>}
      </span>
      {!location&&error&&<Button variant="ghost" disabled={busy} onClick={()=>update('status')}>重新读取</Button>}
      {location?.custom&&<Button variant="ghost" disabled={busy} onClick={()=>update('reset')}><RotateCcw/>恢复默认</Button>}
      <Button variant="outline" disabled={busy} onClick={()=>update('choose')}><FolderOpen/>更改目录</Button>
    </div>
    {error&&<span role="alert">{error}</span>}
  </section>
}
