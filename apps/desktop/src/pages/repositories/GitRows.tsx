import {useState} from 'react'
import {FolderGit2} from 'lucide-react'
import {gitAddress} from '../../api/setup'
import {Button} from '../../components/ui/Button'
import Loader from '@/components/kokonutui/loader'
import {composing} from '../../navigation/keyboard'
import {ExcelTable} from './ExcelTable'
import {validBranch} from './sync'

export type GitRow={url:string;branch:string}
export const blankRow=():GitRow=>({url:'',branch:''})

export function checkRows(rows:GitRow[]){
  const grouped=new Map<string,Set<string>>()
  const entries:GitRow[]=[]
  const errors:string[]=rows.map(({url,branch})=>{
    url=url.trim()
    branch=branch.trim()
    if(!url&&!branch)return ''
    if(!gitAddress(url))return '请检查 Git 地址'
    if(branch&&!validBranch(branch))return '请检查分支名'
    const branches=grouped.get(url)??new Set<string>()
    if(branches.has(branch))return '仓库和分支重复'
    branches.add(branch)
    grouped.set(url,branches)
    entries.push({url,branch})
    return ''
  })
  return {entries,errors,grouped}
}

type Props={
  rows:GitRow[];checked:ReturnType<typeof checkRows>;busy:boolean
  change:(rows:GitRow[])=>void;cancel:()=>void;submit:()=>void;warn:(text:string)=>void
}

export function GitRows({rows,checked,busy,change,cancel,submit,warn}:Props){
  const [jump,setJump]=useState<{row:number}>()
  const {entries,errors,grouped}=checked
  const invalid=errors.findIndex(Boolean)
  return <div className="setup-remote" onKeyDown={event=>{
    if(busy||composing(event.nativeEvent))return
    if(event.key==='Escape'){event.preventDefault();cancel()}
    if(event.key==='Enter'&&(event.ctrlKey||event.metaKey)){event.preventDefault();submit()}
  }}>
    <div inert={busy} style={{minWidth:0}}>
      <ExcelTable headers={['Git 地址','分支']} errors={errors} jump={jump} warn={warn}
        data={rows.map(({url,branch})=>[url,branch])}
        onData={cells=>change(cells.length?cells.map(([url,branch])=>({url,branch})):[blankRow()])}/>
    </div>
    <div className="setup-batch">
      <span role="status">{grouped.size} 个仓库 · {entries.length} 个分支</span>
      {invalid>=0&&<Button type="button" disabled={busy} onClick={()=>setJump({row:invalid})}>
        第 {invalid+1} 行 · {errors[invalid]}</Button>}
      {busy?<Loader className="setup-loader" title="正在拉取仓库…" size="sm"/>:
        <Button type="button" disabled={!entries.length||invalid>=0}
          onClick={submit}><FolderGit2 aria-hidden/>导入仓库</Button>}
    </div>
  </div>
}
