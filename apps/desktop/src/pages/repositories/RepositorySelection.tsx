import React, {useState} from 'react'
import {FolderGit2, GitBranch, X} from 'lucide-react'
import {Button} from '../../preview/ui/button'
import {Command, CommandInput, CommandItem, CommandList} from '../../preview/ui/command'

type Repository = {id:string; name:string; url:string; branch:string}

export function RepositorySelection({repositories, selected, onChange, label='仓库'}:{
  repositories:Repository[]
  selected:string[]
  onChange:(ids:string[])=>void
  label?:string
}) {
  const [query,setQuery]=useState('')
  const terms=query.trim().toLowerCase().split(/\s+/)
  const checked=new Set(selected)
  const visible=repositories.filter(x=>{
    const haystack=[x.name,x.url,x.branch].join(' ').toLowerCase()
    return terms.every(term=>haystack.includes(term))
  })
  const matches=new Set(visible.map(x=>x.id))
  const all=visible.length>0&&visible.every(x=>checked.has(x.id))
  const toggleVisible=()=>onChange(all
    ?selected.filter(id=>!matches.has(id))
    :Array.from(new Set([...selected,...matches])))
  const names=new Map<string,number>()
  for(const x of repositories)names.set(x.name,(names.get(x.name)??0)+1)

  return <section className="grid min-w-0 gap-2">
    <div className="flex min-w-0 flex-wrap items-center justify-between gap-2">
      <strong aria-live="polite">{label} · 已选 {checked.size} / {repositories.length}</strong>
      <Button type="button" variant="ghost" size="sm" disabled={!visible.length} onClick={toggleVisible}>
        {all?'取消全选':'全选'}{query.trim()?'匹配项 ('+visible.length+')':''}
      </Button>
    </div>
    <Command shouldFilter={false} loop label={label+'选择'} className="min-w-0 border border-border">
      <CommandInput value={query} onValueChange={setQuery} aria-label="搜索仓库或分支" placeholder="搜索仓库、地址或分支"/>
      <CommandList className="max-h-[min(26dvh,240px)]">
        {visible.map(x=>{
          const on=checked.has(x.id)
          return <CommandItem key={x.id} value={x.id} data-checked={on} aria-checked={on} aria-label={[x.name,x.branch,on?'已勾选':'未勾选'].join(' · ')}
            onSelect={()=>onChange(on?selected.filter(id=>id!==x.id):[...selected,x.id])}>
            <FolderGit2 aria-hidden className={on?'text-primary':'text-muted-foreground'}/>
            <span className="min-w-0 flex-1 truncate" title={x.url}>{x.name}
              {(names.get(x.name)??0)>1&&<small className="truncate">{x.url}</small>}
            </span>
            <span className="flex max-w-2/5 items-center gap-1 text-xs text-muted-foreground">
              <GitBranch className="size-3.5"/><span className="truncate">{x.branch}</span>
            </span>
          </CommandItem>
        })}
        {!visible.length&&<div className="flex items-center justify-center gap-2 py-5 text-muted-foreground">
          {repositories.length?'无匹配仓库':'暂无仓库'}
          {query&&<Button type="button" variant="ghost" size="sm" onClick={()=>setQuery('')}><X/>清除搜索</Button>}
        </div>}
      </CommandList>
    </Command>
  </section>
}
