import {workspaceBrowser} from '@/api/workspaceBrowser'
import {useState} from 'react'
import {Archive,LoaderCircle} from 'lucide-react'
import {Button} from '@/preview/ui/button'
import {links,type Span} from '../documents/linkStore'
import type {ManifestItem} from './RepositoryManifest'

type Pin={name:string;branch:string;commit:string;url?:string}
type Host=Window & {
  __TAURI_INTERNALS__?:{invoke:(command:string,args:object)=>Promise<string>}
  showSaveFilePicker?:(options:{suggestedName:string})=>Promise<{createWritable:()=>Promise<WritableStream<Uint8Array>>}>
}
const notices:Record<string,string>={
  FORBIDDEN:'仓库访问已失效，请刷新后重试',
  STALE:'仓库版本已变化，请刷新后重试',
  INDEX_NOT_READY:'索引尚未生成',
  BAD_FRAME:'仓库清单或引用无效',
  NOT_PUBLISHED:'尚未建立知识库',
  LIMIT:'打包内容超出限制',
  WRITE:'无法保存，请检查下载目录和可用空间',
  BUSY:'正在更新知识库，请稍后重试',
  CANCELLED:'',
}

// The same pin can occur on several branches. Never enumerate unrelated stores.
async function evidence(pins:Pin[],browser:boolean){
  const scopes=new Map(pins.map(pin=>[JSON.stringify(pin.url?['url',pin.url,pin.commit]:[pin.name,pin.commit]),pin]))
  const result:unknown[]=[]
  const work=Array.from(scopes)
  for(let i=0;i<work.length;i+=8){
    await Promise.all(work.slice(i,i+8).map(async([scope,pin])=>{
      const endpoint=({path,start,end,digest,excerptDigest}:Span)=>
        ({repo:pin.name,commit:pin.commit,path,start,end,digest,excerptDigest})
      for(const row of await links(scope)){
        result.push({from:endpoint(row.from),to:endpoint(row.to),origin:row.origin,kind:row.kind,
          provider:row.provider,created:row.created,selections:row.selections?.map(({from,to})=>({from,to}))})
      }
    }))
  }
  if(workspaceBrowser&&browser){
    const {exportCrossLinks}=await import('../assistant/crossEvidence')
    const cross=await exportCrossLinks(pins.map(({name,commit})=>({repo:name,commit})))
    for(const row of cross)result.push({...(row as object),origin:'agent'})
  }
  return result
}

async function download(host:Host,repositories:ManifestItem[],pins:Pin[]){
  const filename='triAI-'+new Date().toISOString().slice(0,10)+'.tar.gz'
  const destination=await host.showSaveFilePicker?.({suggestedName:filename})
  const response=await fetch('/__triai/bundle',{
    method:'POST',credentials:'same-origin',redirect:'error',cache:'no-store',
    headers:{'Content-Type':'application/json','x-triai-dev':'1'},
    body:JSON.stringify({repositories,pins,links:await evidence(pins,true)}),
  })
  const type=response.headers.get('Content-Type')??''
  if(type.includes('application/json'))throw Error((await response.json()).error)
  if(!response.ok||!response.body||!/^application\/(?:x-)?gzip\b/i.test(type))throw Error('UNAVAILABLE')
  if(destination){
    const output=await destination.createWritable()
    await response.body.pipeTo(output)
  }else{
    const url=URL.createObjectURL(await response.blob())
    const anchor=document.createElement('a')
    anchor.href=url
    anchor.download=filename
    try{anchor.click()}finally{window.setTimeout(()=>URL.revokeObjectURL(url),60000)}
  }
  const missing=Number(response.headers.get('X-TriAI-Incomplete'))
  return missing?'已打包，'+missing+' 个分支索引不完整':destination?'已保存':'已开始下载'
}

export function KnowledgeBundle({rows,pins,disabled=false,browser=false}:{
  rows:ManifestItem[];pins:readonly Pin[];disabled?:boolean;browser?:boolean
}){
  const [busy,setBusy]=useState(false)
  const [notice,setNotice]=useState('')
  async function save(){
    if(busy)return
    setBusy(true)
    setNotice('')
    try{
      const host=window as Host
      const repositories=rows.map(({name,url,branches})=>({name,url,branches}))
      const revisions=pins.map(({name,branch,commit,url})=>({name,branch,commit,...(url?{url}:{})}))
      if(!revisions.length||revisions.some(ref=>!ref.commit))throw Error('INDEX_NOT_READY')
      if(browser){
        if(revisions.length!==rows.reduce((count,row)=>count+row.branches.length,0))throw Error('STALE')
        setNotice(await download(host,repositories,revisions))
      }else{
        if(!host.__TAURI_INTERNALS__)throw Error('UNAVAILABLE')
        const path=await host.__TAURI_INTERNALS__.invoke('triai_bundle',{repositories,pins:revisions,links:await evidence(revisions,false)})
        setNotice(path?'已保存至下载目录':'')
      }
    }catch(error){
      if(error instanceof DOMException&&error.name==='AbortError')return
      const code=error instanceof Error?error.message:String(error)
      setNotice(notices[code]??'打包失败，请检查存储空间后重试')
    }finally{setBusy(false)}
  }
  return <>
    <Button type="button" variant="outline" disabled={disabled||busy} aria-busy={busy} onClick={()=>void save()}>
      {busy?<LoaderCircle className="animate-spin"/>:<Archive/>}{busy?'打包中…':'打包知识库'}
    </Button>
    {notice&&<span role="status">{notice}</span>}
  </>
}
