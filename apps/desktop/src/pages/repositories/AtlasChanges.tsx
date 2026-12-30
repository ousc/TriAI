import {useEffect, useMemo, useRef, useState} from 'react'
import {ArrowRight, ChevronDown, ChevronLeft, ChevronRight, FileDiff, GitCommitHorizontal} from 'lucide-react'
import {Collapsible} from 'radix-ui'
import {init,use} from 'echarts/core'
import {LineChart} from 'echarts/charts'
import {GridComponent,TooltipComponent} from 'echarts/components'
import {CanvasRenderer} from 'echarts/renderers'
import {Button} from '@/preview/ui/button'
import {Input} from '@/preview/ui/input'
import {RepositorySource} from '../documents/Source'
import {AtlasEvolution} from './AtlasEvolution'
import AIDiffReview, {type DiffLine} from '../../components/kokonutui/ai-diff-review'
import '../pulls/pulls.css'
import './atlas-changes.css'

use([LineChart,GridComponent,TooltipComponent,CanvasRenderer])

const browser=import.meta.env.DEV&&import.meta.env.MODE==='browser'
const oid=/^(?:[a-f0-9]{40}|[a-f0-9]{64})$/
type Revision={commit:string;subject:string;time:number}
type Pin={name:string;branch:string;commit:string;url?:string}
type Props={pin:Pin;visit:(path:string,line:number)=>void;from?:string}
type FileChange={path:string;added:number|null;deleted:number|null}
type Page={navigated?:string[];historyOffset?:number;hasOlder?:boolean;history?:Revision[];published?:string[];commit:string;parent:string|null;truncated:boolean;files:FileChange[]}
type Patch=Omit<Page,'files'>&{path:string;patch:string}

async function read(pin:Pin, query:({path:string}|{offset:number})&{compare?:string;from?:string;historyOffset?:number}, signal:AbortSignal){
  const {name,commit,branch,url}=pin
  const args={name,commit,branch,...query}
  const host=(window as Window & {__TAURI_INTERNALS__?:{invoke:(op:string,args:object)=>Promise<unknown>}}).__TAURI_INTERNALS__
  if(host)return host.invoke('triai_changes',args)
  if(!import.meta.env.DEV||import.meta.env.MODE!=='browser')throw Error('UNAVAILABLE')
  const response=await fetch('/__triai/changes',{method:'POST',signal,credentials:'same-origin',redirect:'error',
    headers:{'Content-Type':'application/json','x-triai-dev':'1'},body:JSON.stringify({...args,url})})
  const data=await response.json()
  if(!response.ok||data?.error)throw Error(data?.error||'UNAVAILABLE')
  return data.result
}

function useChanges(pin:Pin,offset:number,path?:string,parent?:string|null,compare?:string,initial?:Page,from?:string){
  const {name,commit,branch,url}=pin
  const [attempt,retry]=useState(0)
  const [state,set]=useState<{page?:Page;patch?:Patch;error?:string}>({})
  useEffect(()=>{
    if(initial)return
    const controller=new AbortController()
    set({})
    read({name,branch,commit,url},path===undefined?{offset,compare,from}:{path,compare,from},controller.signal).then(result=>{
      if(controller.signal.aborted)return
      if(!result||result.commit!==(compare??commit)||typeof result.truncated!=='boolean'||
        (result.parent!==null&&!/^(?:[a-f0-9]{40}|[a-f0-9]{64})$/.test(result.parent)))throw Error('STALE')
      if(from&&result.parent!==from)throw Error('STALE')
      if(path!==undefined){
        if(result.path!==path||result.parent!==parent||typeof result.patch!=='string')throw Error('STALE')
        set({patch:result})
      }else{
        if(!Array.isArray(result.files)||!result.files.every((f:FileChange)=>f&&typeof f.path==='string'&&f.path&&
          [f.added,f.deleted].every(n=>n===null||(Number.isSafeInteger(n)&&n>=0)))||
          (!result.files.length&&result.truncated))throw Error('BAD_FRAME')
        set({page:result})
      }
    }).catch(error=>{
      if(controller.signal.aborted)return
      const reason=error instanceof Error?error.message:error
      set({error:reason==='SHALLOW'?'仓库缺少早期提交，请同步完整历史':reason==='STALE'?'版本已变化，请重新打开仓库':reason==='FORBIDDEN'?'未授权访问':'读取变更失败'})
    })
    return ()=>controller.abort()
  },[name,commit,branch,url,offset,path,parent,attempt,compare,initial,from])
  return {...state,page:initial??state.page,waiting:state.error?<div role="alert">{state.error} <Button size="sm" variant="outline" onClick={()=>retry(i=>i+1)}>重试</Button></div>:<span role="status">读取变更中…</span>}
}

function lines(text:string){
  let left=0,right=0,hunk=false
  return text.split('\n').map(row=>{
    const header=row.match(/^@@ -(\d+)(?:,\d+)? \+(\d+)(?:,\d+)? @@/)
    if(header){
      hunk=true
      left=Number(header[1]);right=Number(header[2])
    }
    const numbered=hunk&&/^[+ -]/.test(row)
    const type:DiffLine['type']=header?'change':!numbered?'context':row[0]==='+'?'add':row[0]==='-'?'remove':'context'
    return {type,text:numbered?row.slice(1):row,left:numbered&&type!=='add'?left++:null,right:numbered&&type!=='remove'?right++:null}
  })
}

function FilePatch({pin,visit,path,parent,compare,from}:Props&{path:string;parent:string|null;compare?:string}){
  const {patch,waiting}=useChanges(pin,0,path,parent,compare,undefined,from)
  const [limit,show]=useState(250)
  const rows=useMemo(()=>patch?lines(patch.patch):[],[patch])
  if(!patch)return waiting
  if(!patch.patch)return <span role="status">无文本差异</span>
  return <div className="pr-patch" aria-label={path}>
    {rows.slice(0,limit).map(({left,right,type,text},i)=>
      <div key={i} data-line={type}>
        <span>{left}</span><span>{right&&(!compare||browser)?<Button variant="ghost" size="sm" aria-label={'查看第 '+right+' 行'} onClick={()=>visit(path,right)}>{right}</Button>:right}</span>
        <AIDiffReview type={type} text={text}/>
      </div>)}
    {rows.length>limit?<Button variant="outline" size="sm" onClick={()=>show(n=>n+250)}>加载更多</Button>:patch.truncated&&<small>仅显示部分差异</small>}
  </div>
}

function ChangePage({pin,visit,offset,forward,back,compare,initial,from}:Props&{compare?:string;initial?:Page;offset:number;forward:(n:number)=>void;back:()=>void}){
  const {page,waiting}=useChanges(pin,offset,undefined,undefined,compare,initial,from)
  const [selected,select]=useState<string>()
  if(!page)return <div>{waiting}{offset>0&&<Button variant="ghost" onClick={back}>上一页</Button>}</div>
  const path=selected??page.files[0]?.path
  return <section className="atlas-changes" aria-label="版本变化">
    <div className="atlas-revisions">
      <GitCommitHorizontal size={16}/><code title={page.parent??undefined}>{page.parent?.slice(0,8)??'首次提交'}</code>
      <ArrowRight size={14}/><code title={page.commit}>{page.commit.slice(0,8)}</code>
      <span>{page.truncated? (offset+1)+'–'+(offset+page.files.length):offset+page.files.length+' 个文件'}</span>
      {offset>0&&<Button size="sm" variant="ghost" onClick={back}>上一页</Button>}
      {page.truncated&&<Button size="sm" variant="ghost" onClick={()=>forward(offset+page.files.length)}>下一页</Button>}
    </div>
    {path?<div className="atlas-files">
      <div className="atlas-paths">{page.files.map(file=>
        <Button key={file.path} aria-pressed={file.path===path} size="sm" variant="ghost" title={file.path} onClick={()=>select(file.path)}>
          <FileDiff size={14}/><bdi>{file.path}</bdi>
          {file.added===null||file.deleted===null?<small>二进制</small>:<><small>+{file.added}</small><small>−{file.deleted}</small></>}
        </Button>)}</div>
      <FilePatch key={path} from={from} compare={compare} path={path} parent={page.parent} pin={pin} visit={visit}/>
    </div>:<span role="status">没有文件变化</span>}
  </section>
}

function Revisions({items,published,current,onSelect}:{
  items:Revision[];published:Set<string>;current:number;onSelect:(index:number)=>void
}){
  const host=useRef<HTMLDivElement>(null)
  const chart=useRef<ReturnType<typeof init>|null>(null)
  const select=useRef(onSelect)
  select.current=onSelect
  useEffect(()=>{
    const element=host.current
    if(!element||!globalThis.ResizeObserver)return
    const instance=init(element)
    chart.current=instance
    instance.on('click',event=>{
      if(event.componentType==='series'&&event.dataIndex>=0)select.current(event.dataIndex)
    })
    const observer=new ResizeObserver(()=>instance.resize())
    observer.observe(element)
    return ()=>{observer.disconnect();instance.dispose();chart.current=null}
  },[])
  useEffect(()=>{
    const commits=items.map(item=>item.commit)
    chart.current?.setOption({
      animation:false,grid:{left:78,right:42,top:10,bottom:10},
      tooltip:{renderMode:'richText',confine:true,borderWidth:0,backgroundColor:'#253044',textStyle:{color:'#fff',fontSize:12},
        formatter:({dataIndex}:{dataIndex:number})=>commits[dataIndex]??''},
      xAxis:{type:'category',show:false,boundaryGap:false,data:commits},
      yAxis:{type:'category',axisLine:{show:false},axisTick:{show:false},axisLabel:{color:'#586378',fontSize:12},
        inverse:true,data:['Git','知识库']},
      series:['#6489c9','#43a38c'].map((color,lane)=>({
        type:'line',color,symbol:'circle',showAllSymbol:true,connectNulls:true,
        // A topological page can contain independent branches, not a parent chain.
        lineStyle:{opacity:browser?0:1},
        label:{show:true,position:'bottom',formatter:'{b}',fontSize:11},
        data:commits.map((sha,i)=>lane&&!published.has(sha)?null:{
          value:[sha,lane],name:sha.slice(0,7),symbolSize:i===current?14:8,
        }),
      })),
    })
    const hostNode=host.current
    const viewport=hostNode?.parentElement
    if(hostNode&&viewport&&items.length>1&&current>=0){
      const x=78+(hostNode.clientWidth-120)*current/(items.length-1)
      if(x<viewport.scrollLeft+42||x>viewport.scrollLeft+viewport.clientWidth-42)
        viewport.scrollLeft=Math.max(0,x-viewport.clientWidth/2)
    }
  },[items,published,current])
  return <div className="atlas-versions-scroll">
    <div role="img" aria-label="Git 与知识版本" ref={host} style={{height:135,minWidth:120+Math.max(0,items.length-1)*78}}/>
  </div>
}

function Comparison({initial,compare,...props}:Props&{initial:Page;compare?:string}){
  const [offsets,set]=useState([0])
  const offset=offsets[offsets.length-1]
  return <ChangePage key={offset} {...props} offset={offset} compare={compare}
    initial={!compare&&!offset&&!props.from?initial:undefined} forward={n=>set([...offsets,n])} back={()=>set(offsets.slice(0,-1))}/>
}

function historyError(error:unknown){
  const code=error instanceof Error?error.message:error
  if(code==='FORBIDDEN'||code==='BAD_COMMIT'||code==='STALE')return '请核对提交是否属于已跟踪的分支'
  if(code==='LIMIT')return '历史记录过多，请缩小范围'
  return '暂时读不到这个版本'
}
function HistoryIndex({pin,to,indexed,done}:{pin:Pin;to:string;indexed:boolean;done:()=>void}){
  const [building,start]=useState(false)
  const [error,fail]=useState('')
  const active=useRef<AbortController|undefined>(undefined)
  useEffect(()=>()=>active.current?.abort(),[])
  async function build(){
    if(active.current)return
    const controller=new AbortController()
    active.current=controller
    start(true);fail('')
    try{
      const {name,branch,commit,url}=pin
      const response=await fetch('/__triai/history',{method:'POST',credentials:'same-origin',redirect:'error',
        signal:controller.signal,headers:{'Content-Type':'application/json','x-triai-dev':'1'},
        body:JSON.stringify({name,branch,commit,url,op:'build',to})})
      const {result,error}=await response.json()
      if(!response.ok||result?.commit!==to||!Number.isSafeInteger(result.files)||result.files<0)throw Error(error||'BUILD')
      if(!controller.signal.aborted)done()
    }catch(error){
      if(!controller.signal.aborted)fail(error instanceof Error&&error.message==='FORBIDDEN'?historyError(error):'历史索引构建失败')
    }finally{active.current=undefined;start(false)}
  }
  return indexed?<span role="status">已完成</span>:<>
    <Button variant="outline" size="sm" onClick={build} disabled={building}>
      {building?'正在建立索引…':error?'重试':'构建历史索引'}
    </Button>
    {error&&<small role="alert">{error}</small>}
  </>
}

function Changes(props:Props){
  const {pin}=props
  const {page,waiting}=useChanges(pin,0)
  const [windowPage,setWindowPage]=useState<Page>()
  const [selection,select]=useState<Revision>()
  const [baseline,setBase]=useState<string>()
  const [archive,open]=useState<{path?:string;line?:number}>()
  const [built,record]=useState(new Set<string>())
  const [expanded,expand]=useState(false)
  const [input,edit]=useState('')
  const [loading,wait]=useState(false)
  const [error,fail]=useState('')
  const active=useRef<AbortController|undefined>(undefined)
  useEffect(()=>()=>active.current?.abort(),[])
  const history=windowPage??page
  const offset=history?.historyOffset??0
  const items=useMemo(()=>{
    const list=history?.history
    if(!Array.isArray(list)||!list.length||new Set(list.map(item=>item?.commit)).size!==list.length||
      !list.every(x=>x&&typeof x.commit==='string'&&oid.test(x.commit)&&typeof x.subject==='string'&&Number.isFinite(x.time)))
      return [{commit:pin.commit,subject:'',time:0}]
    return [...list].reverse()
  },[history,pin.commit])
  const published=useMemo(()=>new Set(Array.isArray(history?.published)?history.published.filter(id=>oid.test(id)):[]),[history])
  if(!page)return waiting
  const target=selection?.commit??pin.commit
  const current=items.findIndex(item=>item.commit===target)
  const revision=items[current]??selection??{commit:pin.commit,subject:'',time:0}
  const compare=target===pin.commit?undefined:target
  const from=baseline
  function choose(item:Revision){
    active.current?.abort()
    active.current=undefined
    wait(false);fail('');edit('');select(item);open(undefined)
  }
  async function load(next:number,id?:string){
    active.current?.abort()
    const controller=new AbortController()
    active.current=controller
    wait(true);fail('')
    try{
      const data=await read(pin,{offset:0,historyOffset:next,compare:id},controller.signal) as Page
      if(controller.signal.aborted)return
      if(data.commit!==(id??pin.commit)||data.historyOffset!==next||!Array.isArray(data.history)||!data.history.length)
        throw Error('STALE')
      const row=id?data.history.find(item=>item.commit===id)??{commit:id,time:0,subject:''}:
        data.history[next>offset?0:data.history.length-1]
      if(!oid.test(row.commit))throw Error('STALE')
      setWindowPage(data)
      choose(row)
    }catch(reason){
      if(!controller.signal.aborted)fail(historyError(reason))
    }finally{
      if(active.current===controller){active.current=undefined;wait(false)}
    }
  }
  function locate(value:string){
    const id=value.trim().toLowerCase()
    if(!oid.test(id)){fail('请输入完整提交 SHA');return}
    const match=items.find(item=>item.commit===id)
    if(match)choose(match)
    else void load(offset,id)
  }
  if(browser&&archive)return <div className="atlas-code">
    <div className="atlas-history-actions">
      <Button size="sm" variant="ghost" onClick={()=>open(undefined)}><ChevronLeft/>版本变化</Button>
      <code title={target}>{target.slice(0,12)}</code>
    </div>
    <RepositorySource pin={{...pin,authorizedHead:pin.commit,commit:target,
      jump:archive.path?{path:archive.path,line:archive.line??1}:undefined}}/>
  </div>
  return <section className="atlas-versions" aria-label="版本变化">
    {browser&&<form className="atlas-history-actions" onSubmit={event=>{event.preventDefault();locate(input)}}>
      <Button type="button" size="sm" variant="ghost" disabled={!history?.hasOlder||loading} onClick={()=>load(offset+items.length)}><ChevronLeft/>更早提交</Button>
      <Button type="button" size="sm" variant="ghost" disabled={!offset||loading} onClick={()=>load(Math.max(0,offset-100))}>较新提交<ChevronRight/></Button>
      <Button type="button" size="sm" variant="ghost" onClick={()=>offset?load(0,pin.commit):locate(pin.commit)}>当前提交</Button>
      <Input aria-label="查找提交" value={input} onChange={event=>edit(event.currentTarget.value)} placeholder="完整提交 SHA"/>
      <Button size="sm" variant="outline" type="submit" disabled={loading||!input.trim()}>定位</Button>
      {loading&&<span role="status">正在读取历史…</span>}
      {error&&<span role="alert">{error}</span>}
    </form>}
    <Revisions items={items} published={published} current={current} onSelect={i=>items[i]&&choose(items[i])}/>
    <div className="atlas-version-evidence">
      {!compare&&<bdi>{pin.branch}</bdi>}
      <code title={target}>{target.slice(0,7)}</code>
      <span>{published.has(target)?compare?'已发布快照':'当前可查询版本':'Git 提交'}</span>
      {revision.time>0&&<time>{new Date(revision.time).toLocaleString('zh-CN',{hour12:false})}</time>}
      {revision.subject&&<bdi className="atlas-subject" title={revision.subject}>{revision.subject}</bdi>}
      {current>=0&&items.length>1&&<div className="atlas-version-switch">
        <Button size="icon-sm" variant="ghost" aria-label="上一提交" disabled={current===0} onClick={()=>choose(items[current-1])}><ChevronLeft/></Button>
        <Button size="icon-sm" variant="ghost" aria-label="下一提交" disabled={current===items.length-1} onClick={()=>choose(items[current+1])}><ChevronRight/></Button>
      </div>}
    </div>
    {browser&&<>
      <div className="atlas-history-actions">
        <Button size="sm" variant="outline" onClick={()=>open({})}>浏览此版本</Button>
        <Button size="sm" variant="ghost" disabled={baseline===target} onClick={()=>setBase(target)}>设为基线</Button>
        {baseline&&<Button size="sm" variant="secondary" title={baseline} onClick={()=>setBase(undefined)}>清除基线 · {baseline.slice(0,8)}</Button>}
        {compare&&<HistoryIndex key={target} pin={pin} to={target} indexed={built.has(target)||!!history?.navigated?.includes(target)}
          done={()=>record(previous=>new Set(previous).add(target))}/>}
      </div>
      <AtlasEvolution pin={pin} from={from} to={target} onSelect={locate}/>
    </>}
    <Collapsible.Root open={expanded} onOpenChange={expand}>
      <Collapsible.Trigger asChild>
        <Button size="sm" variant="ghost" className="atlas-diff-toggle"><ChevronDown/>差异明细</Button>
      </Collapsible.Trigger>
      <Collapsible.Content>
        <Comparison key={JSON.stringify([target,from])} {...props} from={from} initial={page} compare={compare}
          visit={compare?(path,line)=>open({path,line}):props.visit}/>
      </Collapsible.Content>
    </Collapsible.Root>
  </section>
}

export function AtlasChanges(props:Props){
  const {name,branch,commit,url}=props.pin
  return <Changes {...props} key={JSON.stringify([name,branch,commit,url])}/>
}
