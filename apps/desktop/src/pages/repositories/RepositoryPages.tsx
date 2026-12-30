import {ChevronFirst, ChevronLast, ChevronLeft, ChevronRight} from 'lucide-react'
import {Button} from '../../components/ui/Button'

// Bound rendering work, never the number of repositories in a workspace.
export const pageSize=24
export const pageStart=(index:number)=>Math.floor(Math.max(0,index)/pageSize)*pageSize
export function RepositoryPages({start,total,show}:{start:number;total:number;show:(start:number)=>void}){
  if(total<=pageSize)return null
  const last=pageStart(total-1)
  return <div className="repo-pages" role="group" aria-label="仓库翻页">
    <span>{start+1}–{Math.min(start+pageSize,total)} / {total}</span>
    <Button type="button" aria-label="首页" disabled={!start} onClick={()=>show(0)}><ChevronFirst/></Button>
    <Button type="button" aria-label="上一页" disabled={!start} onClick={()=>show(start-pageSize)}><ChevronLeft/></Button>
    <Button type="button" aria-label="下一页" disabled={start>=last} onClick={()=>show(start+pageSize)}><ChevronRight/></Button>
    <Button type="button" aria-label="末页" disabled={start>=last} onClick={()=>show(last)}><ChevronLast/></Button>
  </div>
}
