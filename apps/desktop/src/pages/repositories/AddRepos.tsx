import {directoryKey} from '../../api/directoryScope'
import {DirectoryScope} from './DirectoryScope'
import {useMemo,useState} from 'react'
import {Check,FolderOpen,FolderSearch,X} from 'lucide-react'
import {Button as B} from '@/preview/ui/button'
import {Dialog,DialogContent,DialogTitle} from '@/preview/ui/dialog'
import type {SetupRepository} from '../../api/setup'
import {ManifestButtons,type ManifestItem} from './RepositoryManifest'
import {ExcelTable} from './ExcelTable'
import {checkRows,type GitRow} from './GitRows'
import './add-repositories.css'

const initialRows=1000
type Props={
  directories?:Map<string,string[]>
  onDirectories?:(key:string,dirs:string[])=>void
  busy:boolean
  failure:string
  rows:GitRow[]
  selected:SetupRepository[]
  sources:ManifestItem[]
  choices:number[]
  locate:ManifestItem[]
  checked:ReturnType<typeof checkRows>
  load:(items:ManifestItem[])=>void
  change:(urls:GitRow[],choices:number[])=>void
  pick?:(bind:boolean)=>void
  listOnly?:boolean
  notice?:string
  scan?:()=>void
  skip:()=>void
  close:()=>void
  submit:()=>void
  build:boolean
  canImport:boolean
  warn:(text:string)=>void
}

// Picker grants are ordered by the native host. Keep those rows in place;
// only a branch that belongs to that grant may change its pinned commit.
export function AddRepos({busy,failure,rows,selected,sources,choices,locate,checked,
  directories,onDirectories,load,change,pick,scan,skip,close,submit,build,canImport,warn,listOnly,notice}:Props){
  const [jump,setJump]=useState<{row:number}>()
  const [overrides,setOverrides]=useState<Record<number,string>>({})
  const {cells,errors}=useMemo(()=>{
    const cells=selected.map((repo,i)=>[sources[i]?.url??repo.name,
      overrides[i]??repo.branches[choices[i]]?.name??sources[i]?.branches[0]??''])
    const errors:string[]=selected.map((repo,i)=>repo.branches[choices[i]]?'':'未找到分支')
    rows.forEach(({url,branch},i)=>{
      cells.push([url,branch])
      errors.push(!canImport&&(url||branch)?'当前连接无法导入远程仓库':checked.errors[i])
    })
    while(cells.length<initialRows)cells.push(['',''])
    return {cells,errors}
  },[selected,sources,choices,overrides,rows,checked,canImport])
  const scopes=useMemo(()=>{
    const available=new Map<string,string>()
    selected.forEach((repo,i)=>available.set(directoryKey(repo.name,sources[i]?.url),repo.name))
    checked.grouped.forEach((_,url)=>available.set(directoryKey('',url),url))
    return Array.from(available,([id,name])=>({id,name,includeDirs:directories?.get(id)}))
  },[selected,sources,checked,directories])
  const invalid=errors.findIndex(Boolean)
  const count=listOnly?rows.filter((row,i)=>row.url.trim()&&!errors[i]).length:selected.length+checked.grouped.size
  function update(next:string[][]){
    const unmatched:Record<number,string>={}
    const branches=selected.map((repo,i)=>{
      const value=next[i][1].trim()
      const index=value?repo.branches.findIndex(item=>item.name===value):repo.branches.length?0:-1
      if(index<0)unmatched[i]=value
      return index
    })
    const urls=next.slice(selected.length)
    while(urls.length&&urls[urls.length-1].every(v=>!v))urls.pop()
    setOverrides(unmatched)
    change(urls.map(([url,branch])=>({url,branch})),branches)
  }
  return <Dialog open onOpenChange={open=>{if(!open&&!busy)close()}}>
    <DialogContent aria-describedby={undefined} className="repo-import sm:max-w-xl max-h-[88dvh] overflow-y-auto p-6"
      onEscapeKeyDown={e=>{if(document.activeElement?.closest('.sheetScroll input')||busy)e.preventDefault()}}>
      <DialogTitle>添加仓库</DialogTitle>
      <div className="import-tools">
        {pick&&<B type="button" variant="outline" disabled={busy} onClick={()=>pick(false)}><FolderOpen/>选择目录</B>}
        {scan&&<B type="button" variant="outline" disabled={busy} onClick={scan}><FolderSearch/>扫描父目录</B>}
        {onDirectories&&scopes.length>0&&<DirectoryScope disabled={busy} items={scopes}
          save={(item,dirs)=>onDirectories(item.id,dirs)}/>}
        <div className="grow"/>
        <ManifestButtons rows={[]} disabled={busy} load={load}/>
      </div>
      {pick&&locate.length>0&&<div className="import-tools">
        <B type="button" variant="outline" disabled={busy} onClick={()=>pick(true)}><FolderOpen/>定位 {locate[0].name}</B>
        <B type="button" variant="ghost" disabled={busy} onClick={skip}><X/>跳过</B>
      </div>}
      <div inert={busy} className="min-w-0">
        <ExcelTable headers={['A　仓库地址','B　分支']} data={cells} errors={errors} jump={jump}
          fixedRows={selected.length} onData={update} warn={warn}/>
      </div>
      {invalid>=0?<B type="button" variant="ghost" className="import-problem" onClick={()=>setJump({row:invalid})}>
        第 {invalid+1} 行 · {errors[invalid]}</B>:failure?<small className="import-problem" role="alert">{failure}</small>:
        notice&&<small className="import-notice" role="status">{notice}</small>}
      <div className="import-end">
        <B type="button" variant="ghost" disabled={busy} onClick={close}>取消</B>
        <B type="button" disabled={busy||!count||invalid>=0||!!locate.length} onClick={submit}>
          <Check/>{listOnly?'加入清单':selected.length?'授权并添加':build?'添加并构建':'添加仓库'} {count||''}
        </B>
      </div>
    </DialogContent>
  </Dialog>
}
