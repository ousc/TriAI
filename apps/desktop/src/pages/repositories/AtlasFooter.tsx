import {workspaceBrowser} from '@/api/workspaceBrowser'
import {useEffect,useMemo,useRef,useState} from 'react'
import {useVirtualizer} from '@tanstack/react-virtual'
import {File,GitBranch,Layers,ChevronDown} from 'lucide-react'
import {Popover,Progress} from 'radix-ui'
import {Button} from '@/preview/ui/button'
import {Dialog,DialogContent,DialogTitle} from '@/preview/ui/dialog'
import {Input} from '@/preview/ui/input'
import {Select,SelectContent,SelectItem,SelectTrigger,SelectValue} from '@/preview/ui/select'
import {gitAddress} from '../../api/setup'
import './atlas-footer.css'

type Pin={name:string;commit:string;branch:string;url?:string}
type Props={
  pin:Pin;branches:string[];onBranch?:(branch:string)=>void
  files:readonly string[];indexed?:number;visit:(path:string,line:number)=>void
}
type Coverage={
  remote?:string;published?:string;indexed?:number;files?:string[];skipped?:string[]
  navigationCommit?:string;navigation?:string[];symbols?:string[];text?:string[];binary?:string[]
  failed?:{path:string;reason:string}[]
}
type Group={label:string;paths:string[]}
function coverageGroups(result:Coverage,files:readonly string[],commit:string){
  const approved=result.published===commit
  const navigable=result.navigationCommit===commit
  if(!approved&&!navigable)return
  const known=new Set(files)
  const valid=(paths?:string[])=>[...new Set(paths?.filter(path=>known.has(path)))]
  const approvedPaths=approved?valid(result.files):[]
  const included=new Set([...approvedPaths,...(navigable?valid(result.navigation):[])])
  const groups:Group[]=[]
  const seen=new Set<string>()
  function group(label:string,paths:string[]){
    const unique=paths.filter(path=>!seen.has(path))
    if(!unique.length)return
    for(const path of unique)seen.add(path)
    groups.push({label,paths:unique})
  }
  if(navigable){
    group('符号索引',valid(result.symbols).filter(path=>included.has(path)))
    group('仅文本',valid(result.text).filter(path=>included.has(path)))
  }
  group('已收录',[...included])
  if(navigable){
    group('二进制文件',valid(result.binary))
    const failures=result.failed??[]
    group('文件过大',valid(failures.filter(item=>item.reason==='LIMIT').map(item=>item.path)))
    group('部分内容未识别',valid(failures.filter(item=>item.reason==='PARTIAL').map(item=>item.path)))
  }
  group('未收录',valid(result.skipped))
  return {groups,count:included.size}
}
const sha=/^(?:[a-f0-9]{40}|[a-f0-9]{64})$/
function remoteAddress(value:unknown){
  if(typeof value!=='string'||!gitAddress(value)||/^ssh:\/\/(?!git@)[^/]*@/.test(value))return
  if(/(?:^|\/)(?:gh[pousr]_|github_pat_|glpat-|gitee_pat_|gitcode_pat_)/i.test(value))return
  return value
}

function FileList({paths,open}:{paths:readonly string[];open:(path:string)=>void}){
  const [text,setText]=useState('')
  const scroll=useRef<HTMLDivElement>(null)
  const hits=useMemo(()=>{
    const search=text.trim().toLowerCase()
    return search?paths.filter(path=>path.toLowerCase().includes(search)):paths
  },[text,paths])
  const list=useVirtualizer({count:hits.length,getScrollElement:()=>scroll.current,estimateSize:()=>32,overscan:6})
  return <>
    <Input aria-label="搜索文件" placeholder="搜索文件" value={text} onChange={e=>{
      setText(e.currentTarget.value)
      if(scroll.current)scroll.current.scrollTop=0
    }}/>
    {hits.length?<div ref={scroll} className="atlas-skipped-list" role="list" aria-label="文件列表">
      <div style={{height:list.getTotalSize(),position:'relative'}}>
        {list.getVirtualItems().map(({index,start})=>{
          const path=hits[index]
          return <div role="listitem" key={path} style={{position:'absolute',top:start,width:'100%'}}>
            <Button variant="ghost" size="sm" title={path} onClick={()=>open(path)}>
              <File/><bdi className="truncate">{path}</bdi>
            </Button>
          </div>
        })}
      </div>
    </div>:<small role="status">没有匹配的文件</small>}
  </>
}

export function AtlasFooter({pin,branches,onBranch,files,indexed,visit}:Props){
  const {name,branch,commit,url}=pin
  const [details,show]=useState<Group>()
  const [popup,setPopup]=useState<'version'|'coverage'>()
  const [result,set]=useState<Coverage>({})
  useEffect(()=>{
    set({})
    show(undefined)
    if(!workspaceBrowser||!sha.test(commit))return
    const controller=new AbortController()
    void fetch('/__triai/coverage',{method:'POST',credentials:'same-origin',redirect:'error',cache:'no-store',
      signal:controller.signal,headers:{'Content-Type':'application/json','x-triai-dev':'1'},
      body:JSON.stringify({name,branch,commit,url})}).then(async response=>{
        if(!response.ok)return
        const {result}=await response.json()
        if(!controller.signal.aborted&&result)set(result)
      }).catch(()=>{/* A missing receipt never supplies synthetic coverage. */})
    return ()=>controller.abort()
  },[name,branch,commit,url,indexed])
  const remote=remoteAddress(result.remote)??remoteAddress(url)
  const published=typeof result.published==='string'&&sha.test(result.published)?result.published:undefined
  const same=published===commit
  const navigation=result.navigationCommit===commit
  const count=files.length
  const coverage=useMemo(()=>coverageGroups(result,files,commit),[result,files,commit])
  const raw=coverage?.count??indexed
  const covered=typeof raw==='number'&&Number.isSafeInteger(raw)&&raw>=0&&raw<=count?raw:undefined
  return <>
    <Popover.Root open={popup==='version'} onOpenChange={open=>setPopup(open?'version':undefined)}>
      <Popover.Trigger asChild>
        <Button variant="outline" size="sm" className="atlas-ref" aria-label="版本" title={branch+' · '+commit}>
          <GitBranch/><bdi>{branch||commit.slice(0,8)||'版本'}</bdi><ChevronDown/>
        </Button>
      </Popover.Trigger>
      <Popover.Portal>
        <Popover.Content align="start" sideOffset={6} collisionPadding={12} className="atlas-popover" data-slot="popover-content" aria-label="版本">
          <h3><GitBranch/>版本</h3>
          <div className="atlas-branch">
            <div><strong>跟踪分支</strong>{remote&&<small title={remote}>{remote}</small>}</div>
            {onBranch&&branches.includes(branch)&&branch?<Select value={branch} onValueChange={onBranch}>
              <SelectTrigger aria-label="跟踪分支" size="sm" className="border-transparent"><SelectValue/></SelectTrigger>
              <SelectContent>{branches.filter(Boolean).map(value=><SelectItem key={value} value={value}>{value}</SelectItem>)}</SelectContent>
            </Select>:<bdi>{branch||commit.slice(0,7)}</bdi>}
          </div>
          <div className="atlas-branch">
            <div><strong>查询版本</strong><small title={published??commit}>{branch} · {(published??commit).slice(0,7)}</small></div>
            <span className="atlas-version-state" data-match={same}>{same?'提交一致':published?'仍可查已发布版本':navigation?'仅文件导航':'未确认'}</span>
          </div>
        </Popover.Content>
      </Popover.Portal>
    </Popover.Root>
    <Popover.Root open={popup==='coverage'} onOpenChange={open=>setPopup(open?'coverage':undefined)}>
      <Popover.Trigger asChild>
        <Button variant="ghost" size="sm" className="atlas-coverage" title="索引覆盖" aria-label="索引覆盖">
          <Layers/><span>索引</span><ChevronDown/>
        </Button>
      </Popover.Trigger>
      <Popover.Portal>
        <Popover.Content align="start" sideOffset={6} collisionPadding={12} className="atlas-popover" data-slot="popover-content" aria-label="索引覆盖">
          <h3><Layers/>索引覆盖</h3>
          <div className="atlas-count"><strong>{covered?.toLocaleString()??'—'}</strong>
            <span>/ {count?count.toLocaleString():'—'} 个文件已收录</span>
          </div>
          {count>0&&covered!==undefined&&<>
            <Progress.Root className="atlas-progress" value={covered} max={count} aria-label="索引覆盖">
              <Progress.Indicator style={{width:(100*covered/count)+'%'}}/>
            </Progress.Root>
            <div className="atlas-groups">
              {coverage?.groups.map(group=><Button key={group.label} size="sm" variant="ghost"
                onClick={()=>{setPopup(undefined);show(group)}}>
                <span>{group.label}</span><strong>{group.paths.length.toLocaleString()}</strong>
              </Button>)}
            </div>
          </>}
        </Popover.Content>
      </Popover.Portal>
    </Popover.Root>
    <Dialog open={!!details} onOpenChange={open=>{if(!open)show(undefined)}}>
      {details&&<DialogContent className="sm:max-w-xl min-w-0" aria-describedby={undefined}>
        <DialogTitle>{details.label} · {details.paths.length.toLocaleString()}</DialogTitle>
        {details.label==='部分内容未识别'&&<p className="text-sm text-muted-foreground">
          文件可以打开，但部分语法或宏未能识别，查找定义和调用时可能漏掉结果。
        </p>}
        <FileList paths={details.paths} open={path=>{show(undefined);visit(path,1)}}/>
      </DialogContent>}
    </Dialog>
  </>
}
