import {useRef,useState} from 'react'
import {Network,FolderOpen} from 'lucide-react'
import {Dialog,DialogTrigger,DialogContent,DialogTitle,DialogDescription} from '@/preview/ui/dialog'
import {Button} from '@/preview/ui/button'
import {Architecture} from './Architecture'
import {readSnapshot,type Snapshot} from './model'

export function OpenArchitecture(){
  const [snapshot,set]=useState<Snapshot>()
  const [message,report]=useState('')
  const file=useRef<HTMLInputElement>(null)
  const seq=useRef(0)
  async function read(input?:File){
    if(!input)return
    const id=++seq.current
    report('正在读取架构快照…')
    try {
      if(input.size>384*1024*1024)throw Error('完整文件较大，请选择同一批次的 overview.json 查看分组和代表证据。')
      const text=await input.text()
      if(id!==seq.current)return
      const result=readSnapshot(JSON.parse(text))
      set(result);report('')
    } catch(e){
      if(id===seq.current)report(e instanceof Error&&!(e instanceof SyntaxError)?e.message:'无法读取快照，请检查 JSON 文件是否完整。')
    }
  }
  return <Dialog onOpenChange={open=>{if(!open){seq.current++;set(undefined);report('')}}}>
    <DialogTrigger asChild><Button type="button" variant="outline" size="sm"><Network/>系统架构</Button></DialogTrigger>
    <DialogContent className="ar-dialog" onDragOver={e=>e.preventDefault()} onDrop={e=>{e.preventDefault();void read(e.dataTransfer.files[0])}}>
      <div className="ar-row">
        <DialogTitle>系统架构</DialogTitle>
        <Button type="button" variant="outline" onClick={()=>file.current?.click()}><FolderOpen/>{snapshot?'切换快照':'打开架构快照'}</Button>
        <input hidden ref={file} type="file" accept=".json,application/json" aria-label="架构快照" onChange={e=>{
          void read(e.currentTarget.files?.[0]);e.currentTarget.value=''
        }}/>
        <DialogDescription>{snapshot?'快照 '+snapshot.release.slice(0,12):'选择或拖入 TriAI 生成的 overview.json 或 architecture.json，即可离线查看架构和来源。'}</DialogDescription>
        {message&&<small role="status">{message}</small>}
      </div>
      {snapshot&&<Architecture key={seq.current} snapshot={snapshot}/>}
    </DialogContent>
  </Dialog>
}
