import {useRef,createContext,useContext,useEffect,useState} from 'react'
import {Database,FileDown,FolderGit2} from 'lucide-react'
import {Button} from '@/preview/ui/button'
import {extensionPicker,publishedSelection,setupPicker} from '@/api/setup'
import {setupPort} from '../assistant/repositoryPort'
import {KnowledgeBundle} from '../repositories/KnowledgeBundle'
import {ManifestButtons,manifest,restoreManifest,type ManifestItem} from '../repositories/RepositoryManifest'

type Pin={name:string;branch:string;commit:string;url?:string}
type Catalog={rows:ManifestItem[];pins:readonly Pin[]}
export const BrowserTransfer=createContext<{
  rows:ManifestItem[];load:(items:ManifestItem[])=>void;revisions:()=>Promise<Pin[]>
}|null>(null)

function download(rows:ManifestItem[]){
  const url=URL.createObjectURL(new Blob([manifest(rows)],{type:'application/json'}))
  const link=document.createElement('a')
  link.href=url
  link.download='triAI.repositories.json'
  try{link.click()}finally{window.setTimeout(()=>URL.revokeObjectURL(url),1000)}
}

export function Transfer(){
  const input=useRef<HTMLInputElement>(null)
  const browser=useContext(BrowserTransfer)
  const [catalog,setCatalog]=useState<Catalog>()
  const [warning,notify]=useState('')
  const [reload,retry]=useState(0)
  useEffect(()=>{
    let active=true
    setCatalog(undefined)
    notify('')
    async function read():Promise<Catalog>{
      if(browser)return {rows:browser.rows,pins:browser.rows.length?await browser.revisions():[]}
      const saved=await publishedSelection()
      return {rows:restoreManifest(saved),pins:saved.repositories}
    }
    void read().then(data=>{
      if(active)setCatalog(data)
    }).catch(()=>{
      if(!active)return
      setCatalog({rows:browser?.rows??[],pins:[]})
      if(browser?.rows.length)notify('无法读取仓库版本')
    })
    return ()=>{active=false}
  },[browser?.rows,reload])

  function load(rows:ManifestItem[]){
    notify('')
    if(browser){browser.load(rows);return}
    const picker=extensionPicker()??setupPicker()
    const port=picker&&setupPort(picker)
    if(!port||port.snapshot().blocked){notify('当前工作区无法导入仓库');return}
    if(port.snapshot().busy){notify('请先完成当前仓库操作');return}
    port.importRows(rows)
  }
  const rows=browser?.rows??catalog?.rows??[]
  return <>
    <section className="aux-card">
      <h2><FolderGit2/>仓库清单</h2>
      <div className="preferences-row">
        <span>{rows.length} 个仓库</span>
        <div className="flex flex-wrap items-center gap-2">
          <ManifestButtons rows={browser?[]:rows} load={load} disabled={false}/>
          {browser&&!!rows.length&&<Button variant="outline" onClick={()=>{
            try{download(rows);notify('')}catch{notify('无法导出仓库清单')}
          }}><FileDown/>导出 JSON</Button>}
        </div>
      </div>
    </section>
    <section className="aux-card">
      <h2><Database/>知识库</h2>
      <div className="preferences-row">
        <span>知识库与仓库清单</span>
        {browser&&<>
          <input hidden ref={input} type="file" accept=".gz,.tgz" onChange={async e=>{
            const file=e.target.files?.[0]
            e.target.value=''
            if(!file)return
            try{notify(await (await import('../repositories/restoreBundle')).restoreBundle(file,load))}
            catch{notify('未能恢复知识包，请核对文件及仓库版本')}
          }}/>
          <Button variant="outline" onClick={()=>input.current?.click()}>导入知识包</Button>
        </>}
        <KnowledgeBundle browser={!!browser} rows={rows} pins={catalog?.pins??[]} disabled={!catalog?.pins.length}/>
      </div>
      {warning&&<div className="preferences-row">
        <span role="alert">{warning}</span>
        <Button variant="ghost" onClick={()=>retry(n=>n+1)}>刷新</Button>
      </div>}
    </section>
  </>
}
