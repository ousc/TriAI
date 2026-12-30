import {useState} from 'react'
import {FolderTree} from 'lucide-react'
import {Button} from '@/preview/ui/button'
import {Dialog,DialogContent,DialogDescription,DialogFooter,DialogTitle} from '@/preview/ui/dialog'
import {Textarea} from '@/preview/ui/textarea'
import {Select,SelectContent,SelectItem,SelectTrigger,SelectValue} from '@/preview/ui/select'
import {validDirectories} from '../../api/directoryScope'

type Choice={id:string;name:string;includeDirs?:string[]}
type Props={
  items:Choice[]
  disabled?:boolean
  save:(item:Choice,dirs:string[])=>void|Promise<void>
  action?:string
}
export function DirectoryScope({items,disabled,save,action='确定'}:Props){
  const [draft,edit]=useState<{item:Choice;text:string}>()
  const [busy,wait]=useState(false)
  const [error,warn]=useState('')
  const dirs=(draft?.text??'').split(/\r?\n/).map(path=>path.trim()).filter(Boolean).map(path=>path.replace(/\/+$/,''))
  const valid=validDirectories(dirs)
  const start=(item:Choice)=>{edit({item,text:item.includeDirs?.join('\n')??''});warn('')}
  const n=items.length===1?items[0].includeDirs?.length:items.filter(i=>i.includeDirs?.length).length
  return <Dialog open={!!draft} onOpenChange={open=>{if(!open&&!busy)edit(undefined)}}>
    <Button type="button" variant="ghost" size="sm" disabled={disabled||busy||!items.length}
      title={items.length===1?items[0].includeDirs?.join('、')||'全部目录':undefined}
      onClick={()=>start(items[0])}><FolderTree/>索引目录{n?' · '+n:''}</Button>
    {draft&&<DialogContent className="sm:max-w-md">
      <DialogTitle>索引目录</DialogTitle>
      <DialogDescription>只分析所列目录及其子目录。每行填写一个相对仓库根目录的路径，留空则分析整个仓库。</DialogDescription>
      {items.length===1?<bdi className="truncate text-sm">{draft.item.name}</bdi>:
        <Select disabled={busy} value={draft.item.id} onValueChange={key=>{
          const item=items.find(i=>i.id===key)
          if(item)start(item)
        }}>
          <SelectTrigger aria-label="选择仓库"><SelectValue/></SelectTrigger>
          <SelectContent>{items.map(i=><SelectItem key={i.id} value={i.id}>{i.name}</SelectItem>)}</SelectContent>
        </Select>}
      <Textarea aria-label="目录列表" aria-invalid={!valid} disabled={busy} className="min-h-28 max-h-64 font-mono"
        value={draft.text} placeholder={'src\ndocs/guide'} onChange={e=>{edit({...draft,text:e.target.value});warn('')}}/>
      {!valid?<small role="alert">请使用不重复的相对目录，如 src 或 docs/guide。不能包含空目录、.、.. 或 .git。</small>:
        error&&<small role="alert">{error}</small>}
      <DialogFooter>
        <Button type="button" variant="ghost" disabled={busy} onClick={()=>edit(undefined)}>取消</Button>
        <Button type="button" disabled={!valid||busy} onClick={async()=>{
          wait(true);warn('')
          try{await save(draft.item,dirs);edit(undefined)}
          catch(e){if(!(e instanceof Error&&e.message==='CANCELLED'))warn(e instanceof Error&&e.message==='STALE'?'仓库已变更，请重新打开':e instanceof Error&&e.message==='NO_DIRECTORY'?'当前版本中找不到指定目录，请检查路径':'未能保存索引目录，请重试')}
          finally{wait(false)}
        }}>{busy?'正在保存…':action}</Button>
      </DialogFooter>
    </DialogContent>}
  </Dialog>
}
