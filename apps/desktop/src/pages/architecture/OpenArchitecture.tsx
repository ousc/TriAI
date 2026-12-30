import {setBuildSnapshot} from '../../api/atlasBuild'
import {importArchive,listArchives,openArchive,removeArchive,type Archive} from './atlasShelf'
import type {Knowledge} from './knowledge'
import {KnowledgeView} from './KnowledgeView'
import {useRef,useState} from 'react'
import {Network,FolderOpen} from 'lucide-react'
import {Dialog,DialogTrigger,DialogContent,DialogTitle,DialogDescription} from '@/preview/ui/dialog'
import {Button} from '@/preview/ui/button'
import {Architecture} from './Architecture'
import {readSnapshot,type Snapshot} from './model'

export function OpenArchitecture({label='系统架构'}:{label?:string}){
  const [saved,update]=useState<Archive[]>([])
  const [name,title]=useState('')
  const [removing,ask]=useState<string>()
  function reset(){
    const id=++seq.current
    set(undefined);show(undefined);report('');title('');ask(undefined);update([])
    return id
  }
  async function library(){
    const id=reset()
    try{
      const rows=await listArchives()
      if(id===seq.current)update(rows)
    }catch{if(id===seq.current)report('本机存储暂不可用，仍可临时查看文件。')}
  }
  async function reopen(entry:Archive){
    const id=++seq.current
    report('正在校验知识包…')
    try{
      const data=await openArchive(entry)
      if(id===seq.current){show(data);title(entry.name);report('')}
    }catch{if(id===seq.current)report('无法打开本机副本，请重新导入知识包。')}
  }
  async function remove(key:string){
    const id=++seq.current
    try{
      await removeArchive(key)
      if(id===seq.current)void library()
    }catch{if(id===seq.current)report('移除本机副本失败。')}
  }
  const [snapshot,set]=useState<Snapshot>()
  const [knowledge,show]=useState<Knowledge>()
  const [message,report]=useState('')
  const file=useRef<HTMLInputElement>(null)
  const seq=useRef(0)
  async function read(input?:File){
    if(!input)return
    const id=++seq.current
    report('正在读取架构快照…')
    try {
      if(input.name.endsWith('.atlas.gz')){
        const result=await importArchive(input,()=>id===seq.current)
        if(!result||id!==seq.current)return
        set(undefined);show(result.knowledge);title(input.name)
        report(result.entry?'':'仅本次打开。本机存储不可用或空间不足，未保留副本。')
        return
      }
      const text=await input.text()
      if(id!==seq.current)return
      const result=readSnapshot(JSON.parse(text))
      const count=setBuildSnapshot(result)
      const omitted=result.edges.reduce((n,e)=>e.kind==='gn-external'&&e.status==='verified'?n+(e.hidden??0):n,0)
      show(undefined);set(result);report(count?'构建依赖 '+count+' 条'+(omitted?'，快照另有 '+omitted+' 条未附来源':''):'')
    } catch(e){
      if(id===seq.current)report(e instanceof Error&&!(e instanceof SyntaxError)?e.message:'无法读取快照，请检查 JSON 文件是否完整。')
    }
  }
  return <Dialog onOpenChange={open=>{if(open)void library();else reset()}}>
    <DialogTrigger asChild><Button type="button" variant="outline" size="sm"><Network/>{label}</Button></DialogTrigger>
    <DialogContent className="ar-dialog" onDragOver={e=>e.preventDefault()} onDrop={e=>{e.preventDefault();void read(e.dataTransfer.files[0])}}>
      <div className="ar-row">
        <DialogTitle>{knowledge?'只读知识包':'系统架构'}</DialogTitle>
        {(knowledge||snapshot)&&<Button type="button" variant="ghost" size="sm" onClick={()=>void library()}>切换来源</Button>}
        <Button type="button" variant="outline" onClick={()=>file.current?.click()}><FolderOpen/>{snapshot||knowledge?'切换文件':'打开知识包或快照'}</Button>
        <input hidden ref={file} type="file" accept=".gz,.json,application/json" aria-label="架构快照" onChange={e=>{
          void read(e.currentTarget.files?.[0]);e.currentTarget.value=''
        }}/>
        <DialogDescription>{knowledge?name+' · '+knowledge.repositories.length+' 个仓库 · '+knowledge.links.length+' 条记录 · 只读':snapshot?'快照 '+snapshot.release.slice(0,12):'导入的 .atlas.gz 知识包会保留在本机，仅供只读查看。架构 JSON 仅本次打开。'}</DialogDescription>
        {message&&<small role="status">{message}</small>}
      </div>
      {!knowledge&&!snapshot&&!!saved.length&&<section className="atlas-shelf" aria-label="本机知识包">
        {saved.map(entry=><div key={entry.id}>
          <Button variant="ghost" onClick={()=>void reopen(entry)} title={entry.name}>
            <span>{entry.name}</span><small>{entry.count} 仓 · {entry.release.slice(0,12)}</small>
          </Button>
          {removing===entry.id?<><Button size="sm" variant="ghost" onClick={()=>ask(undefined)}>取消</Button>
            <Button size="sm" variant="outline" onClick={()=>void remove(entry.id)}>确认移除本机副本</Button></>:
            <Button size="sm" variant="ghost" onClick={()=>ask(entry.id)}>移除</Button>}
        </div>)}
      </section>}
      {snapshot&&<Button size="sm" variant="ghost" onClick={()=>{seq.current++;setBuildSnapshot(undefined);set(undefined);show(undefined);report('')}}>移除快照</Button>}
      {knowledge&&<KnowledgeView key={knowledge.release} snapshot={knowledge}/>}
      {snapshot&&<Architecture key={seq.current} snapshot={snapshot}/>}
    </DialogContent>
  </Dialog>
}
