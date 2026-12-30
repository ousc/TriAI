import * as Collapsible from '@radix-ui/react-collapsible'
import {ChevronRight,RotateCcw} from 'lucide-react'
import Todo,{type TodoItem} from '@/preview/kokonutui/ai-todo'
import {Button} from '@/preview/ui/button'

export type TaskDetail={
  key:string; label:string; revision:string; phase:string; steps:TodoItem[]
  error?:string; action?:'cancel'|'retry'; disabled?:boolean; execute:()=>void
}
export function TaskDetails({tasks,focus,onSelect}:{tasks:TaskDetail[];focus:string;onSelect:(id:string)=>void}){
  const selected=tasks.some(t=>t.key===focus)||focus==='-'?focus:tasks[0]?.key
  return <div className="taskRows">{tasks.map(t=>
    <Collapsible.Root key={t.key} open={selected===t.key} onOpenChange={open=>onSelect(open?t.key:'-')}>
      <Collapsible.Trigger asChild>
        <Button variant="ghost" size="sm" title={t.label}>
          <ChevronRight aria-hidden className={selected===t.key?'rotate-90':''}/>
          <span className="truncate flex-1 text-left">{t.label}</span>
          <small className={t.error?'bad':''}>{t.phase}</small>
        </Button>
      </Collapsible.Trigger>
      <Collapsible.Content className="taskDetail">
        {(t.steps.length>1||t.steps[0]&&t.steps[0].content!==t.phase)&&
          <Todo className="taskStages" title="索引阶段" todos={t.steps}/>}
        {t.error&&<small role="alert" className="bad">{t.error}</small>}
        <div className="recover">
          <small>{t.revision}</small>
          {t.action&&<Button size="sm" variant={t.action==='retry'?'outline':'ghost'} disabled={t.disabled}
            onClick={t.execute}>{t.action==='retry'?<><RotateCcw/>重试</>:'取消任务'}</Button>}
        </div>
      </Collapsible.Content>
    </Collapsible.Root>)}</div>
}
