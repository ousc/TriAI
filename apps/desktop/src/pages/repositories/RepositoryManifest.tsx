import {directoryFields,sameDirectories,type DirectoryScope} from '../../api/directoryScope'
import {useRef,useState} from 'react'
import {FileDown,FileUp,FolderMinus,X} from 'lucide-react'
import {gitAddress,publishedSelection,removeRepository,type SavedSetup} from '../../api/setup'
import {Button} from '@/preview/ui/button'
import {Input} from '@/preview/ui/input'
import {validBranch} from './sync'
import {Modal} from '../../components/ui/Modal'
import {RepositoryPages,pageSize} from './RepositoryPages'

export type ManifestItem=DirectoryScope&{name:string;url:string|null;branches:string[]}
const format='triAI.repositories'
const maxBytes=16*1024*1024
function portable(url:unknown):url is string{
  return typeof url==='string'&&gitAddress(url)&&!/^ssh:\/\/(?!git@)[^/]*@/.test(url)
}
function validName(value:unknown):value is string{
  return typeof value==='string'&&!!value.trim()&&value!=='.'&&value!=='..'&&
    !/[\\/:\p{Cc}\p{Cs}]/u.test(value)&&new TextEncoder().encode(value).length<=255
}
// Only these fields cross machines. In particular never spread a native record.
export function manifest(rows:ManifestItem[]){
  return JSON.stringify({format,version:1,repositories:rows.map(({name,url,branches,includeDirs})=>{
    if(!validName(name)||!branches.length||branches.some(b=>!validBranch(b)))throw Error()
    return {...directoryFields(includeDirs),name,url:portable(url)?url:null,branches:[...new Set(branches)]}
  })},null,2)
}
export function parseManifest(text:string):ManifestItem[]{
  const value=JSON.parse(text.replace(/^\uFEFF/,''))
  if(value?.format!==format||value.version!==1||!Array.isArray(value.repositories)||!value.repositories.length)throw Error()
  const result:ManifestItem[]=[]
  const remotes=new Map<string,ManifestItem>()
  for(const item of value.repositories){
    if(!validName(item?.name)||!(item.url===null||portable(item.url))||
      !Array.isArray(item.branches)||!item.branches.length||!item.branches.every(validBranch))throw Error()
    const current=item.url?remotes.get(item.url):undefined
    if(current){
      if(current.name!==item.name||!sameDirectories(current,directoryFields(item.includeDirs)))throw Error()
      for(const branch of item.branches)current.branches.push(branch)
    }else{
      const safe={...directoryFields(item.includeDirs),name:item.name,url:item.url,branches:item.branches}
      if(item.url)remotes.set(item.url,safe)
      result.push(safe)
    }
  }
  for(const row of result)row.branches=[...new Set(row.branches)]
  return result
}

// Match portable metadata to the entire ordered selection, including commits.
// An extension draft must never overwrite the metadata of a published selection.
const cacheKey='triai.repositoryManifest.v1'
const draftKey=cacheKey+'.extension'
const identity=(saved:SavedSetup)=>JSON.stringify(saved.repositories.map(r=>[r.name,r.branch,r.commit]))
export function rememberManifest(saved:SavedSetup,rows:ManifestItem[],extension=false){
  try{localStorage.setItem(extension?draftKey:cacheKey,JSON.stringify({id:identity(saved),text:manifest(rows)}))}catch{/* Storage may be disabled. */}
}
export function restoreManifest(saved:SavedSetup):ManifestItem[]{
  try{
    const cached=JSON.parse(localStorage.getItem(cacheKey)??'null')
    const draft=JSON.parse(localStorage.getItem(draftKey)??'null')
    const id=identity(saved)
    const rows:ManifestItem[]=cached?.id===id?parseManifest(cached.text):
      draft?.id===id?parseManifest(draft.text):
      cached&&draft&&JSON.stringify([...JSON.parse(cached.id),...JSON.parse(draft.id)])===id?
        [...parseManifest(cached.text),...parseManifest(draft.text)]:[]
    if(rows.length===saved.repositories.length&&rows.every((row,i)=>row.name===saved.repositories[i].name&&
        row.branches[0]===saved.repositories[i].branch))return rows.map(({name,url,branches},i)=>({name,url,branches,...directoryFields(saved.repositories[i].includeDirs)}))
  }catch{/* A stale cache must never change the native selection. */}
  return saved.repositories.map(({name,branch,includeDirs})=>({name,url:null,branches:[branch],...directoryFields(includeDirs)}))
}

async function writeManifest(rows:ManifestItem[]){
  const bridge=(window as Window & {__TAURI_INTERNALS__?:{invoke:(op:string,args:object)=>Promise<boolean>}}).__TAURI_INTERNALS__
  if(!bridge)throw Error()
  return bridge.invoke('triai_manifest',{json:manifest(rows)})
}

// The native command validates the exact slot and original receipt, asks
// the user for confirmation and publishes a successor only on success.
export async function removePublished(saved:SavedSetup,index:number){
  if(saved.repositories.length<2)throw Error('LAST_REPOSITORY')
  const row=saved.repositories[index]
  if(!row)throw Error('STALE')
  const result=await removeRepository(index,row)
  const repositories=saved.repositories.filter((_,i)=>i!==index)
  const portable=restoreManifest(saved)
  rememberManifest(saved,portable)
  rememberManifest({repositories},portable.filter((_,i)=>i!==index),true)
  return result
}

function PublishedRemoval(){
  const trigger=useRef<HTMLButtonElement>(null)
  const [rows,show]=useState<SavedSetup>()
  const [message,status]=useState('')
  const [busy,working]=useState(false)
  const [query,search]=useState('')
  const [start,page]=useState(0)
  const [done,complete]=useState(false)
  const needle=query.trim().toLowerCase()
  const matches=rows?.repositories.flatMap((entry,index)=>
    [entry.name,entry.branch,entry.commit].some(v=>v.toLowerCase().includes(needle))?[{entry,index}]:[])??[]
  function close(){
    show(undefined)
    search('')
    page(0)
    requestAnimationFrame(()=>trigger.current?.focus())
  }
  async function open(){
    working(true);status('')
    try{
      const saved=await publishedSelection()
      if(saved.repositories.length<2){status('至少保留一个仓库');return}
      show(saved)
    }catch{status('无法读取仓库')}
    finally{working(false)}
  }
  async function remove(index:number){
    if(!rows||busy)return
    working(true);status('')
    try{
      await removePublished(rows,index)
      complete(true)
      status('索引已重建，重启后生效')
      close()
    }catch(error){
      const code=error instanceof Error?error.message:''
      if(code==='CANCELLED')return
      close()
      status(code==='BUSY'?'请先处理待添加仓库':code==='STALE'?'工作区已变化，请重启':'移出失败')
    }finally{working(false)}
  }
  return <>
    <Button type="button" ref={trigger} disabled={busy||done} onClick={()=>void open()}>
      <FolderMinus/>移出仓库
    </Button>
    {message&&<span role="status">{message}</span>}
    {rows&&<Modal title="移出仓库" className="ask-window" close={()=>{if(!busy)close()}}>
      <div className="flex items-center gap-3 mb-3">
        <strong className="grow">{busy?'正在处理…':'移出仓库'}</strong>
        <Button type="button" aria-label="关闭" disabled={busy} onClick={close}><X/></Button>
      </div>
      <Input aria-label="搜索仓库" value={query} disabled={busy} placeholder="仓库、分支或提交"
        onChange={event=>{search(event.currentTarget.value);page(0)}}/>
      <RepositoryPages total={matches.length} start={start} show={page}/>
      {!matches.length&&<p role="status">没有匹配的仓库</p>}
      {matches.slice(start,start+pageSize).map(({entry,index})=>
        <div className="flex items-center gap-3 py-2" key={index}>
          <div className="min-w-0 grow">
            <div className="truncate" title={entry.name}>{index+1} · {entry.name}</div>
            <small className="block truncate" title={entry.commit}>{entry.branch} · {entry.commit.slice(0,12)}</small>
          </div>
          <Button type="button" disabled={busy} aria-label={'移出 '+entry.name+' '+entry.branch}
            onClick={()=>void remove(index)}><FolderMinus/>移出</Button>
        </div>)}
    </Modal>}
  </>
}

export function PublishedExport(){
  const [busy,working]=useState(false)
  const [message,status]=useState('')
  async function download(){
    working(true);status('')
    try{
      const saved=await publishedSelection()
      const rows=restoreManifest(saved)
      if(!rows.length)throw Error()
      rememberManifest(saved,rows)
      if(await writeManifest(rows))status('已导出')
    }catch{status('导出失败')}
    finally{working(false)}
  }
  return <>
    <PublishedRemoval/>
    <Button type="button" variant="outline" disabled={busy} onClick={()=>void download()}><FileDown/>导出 JSON</Button>
    {message&&<span role="status">{message}</span>}
  </>
}

export function ManifestButtons({rows,load,disabled}:{
  rows:ManifestItem[];load?:(rows:ManifestItem[])=>void;disabled:boolean
}){
  const input=useRef<HTMLInputElement>(null)
  const [message,status]=useState('')
  const [busy,working]=useState(false)
  async function save(){
    working(true);status('')
    try{
      if(await writeManifest(rows))status('已导出')
    }catch{status('导出失败')}
    finally{working(false)}
  }
  async function read(file:File){
    working(true);status('')
    try{
      if(file.size>maxBytes)throw Error()
      load?.(parseManifest(await file.text()))
    }catch{status('清单格式无效')}
    finally{working(false)}
  }
  return <>
    {load&&<>
      <Input hidden style={{display:'none'}} type="file" accept=".json,application/json" ref={input}
        onChange={event=>{
          const file=event.currentTarget.files?.[0]
          event.currentTarget.value=''
          if(file)void read(file)
        }}/>
      <Button type="button" variant="ghost" disabled={busy||disabled} onClick={()=>input.current?.click()}><FileUp/>导入 JSON</Button>
    </>}
    {rows.length>0&&<Button type="button" variant="outline" disabled={busy||disabled||rows.some(row=>!row.branches.length)}
      onClick={()=>void save()}><FileDown/>导出 JSON</Button>}
    {message&&<span role="status">{message}</span>}
  </>
}
