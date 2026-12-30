import {workspaceBrowser} from '@/api/workspaceBrowser'
import {useEffect,useRef,useState} from 'react'
import Tree,{type DataNode} from '@rc-component/tree'
import '@rc-component/tree/assets/index.css'
import {lookup,type UsagePin} from '../documents/Usages'
import {readPinnedSource} from '../documents/Source'
import {callPlan,here,type Head,type Call} from '../documents/callPlan'
import type {FileEntry} from '../documents/library'
import {interfaceAt,implementsMethod} from '../documents/interfaceBinding'
import {importedTarget} from '../documents/importBinding'
import {entry} from '../documents/library'
import {isSourcePath} from '../documents/sourceTargets'
import {Tabs} from 'radix-ui'
import {ArrowLeft,CornerDownRight,ChevronRight,FileCode2} from 'lucide-react'
import {Button} from '@/preview/ui/button'
import './atlas-calls.css'

type Point={path:string;line?:number;column?:number}
type Step={symbol:string;head?:Point;edge?:Point;implementation?:boolean;unknown?:boolean}
type Direction='in'|'out'
type Pin=UsagePin&{workspace?:string;repository?:string}
type Branch={children:Step[];notice?:string;head?:Point;edge?:Point}
type TreeProps={pin:Pin;site?:Point;symbol:string;visit:(path:string,line:number,symbol?:string,column?:number)=>void}
const address=(p:Point)=>p.path.split('/').pop()+':'+p.line+(p.column?':'+p.column:'')
const stepKey=(node:Step)=>{
  const p=node.head??node.edge
  return JSON.stringify([node.symbol,p?.path,p?.line,p?.column])
}

export function explorer(pin:Pin,signal:AbortSignal){
  async function load(path:string){
    const source=await readPinnedSource(pin,path)
    signal.throwIfAborted()
    if(source.image||typeof source.body!=='string')throw Error()
    const file=await entry(path,source.body)
    const plan=source.plan??await callPlan(file)
    signal.throwIfAborted()
    return {file,plan}
  }
  type Unit=Awaited<ReturnType<typeof load>>
  const files=new Map<string,Promise<Unit>>()
  function read(path:string){
    signal.throwIfAborted()
    if(!files.has(path))files.set(path,load(path))
    return files.get(path)!
  }
  const results=new Map<string,ReturnType<typeof lookup>>()
  // Names only narrow the files to inspect. No search result is an edge.
  async function candidates(name:string,kind:'call'|'declaration',skip:string,site:{line:number;column:number},check:(unit:Unit)=>void|Promise<void>){
    let hints:{paths:string[];partial:boolean}|undefined
    if(workspaceBrowser&&!('__TAURI_INTERNALS__' in window)){
      const response=await fetch('/__triai/usages',{method:'POST',signal,
        headers:{'Content-Type':'application/json','x-triai-dev':'1'},
        body:JSON.stringify({...pin,symbol:name,anchor:{path:skip,line:site.line,column:site.column,kind}})})
      const data=await response.json()
      if(!response.ok||data.error)throw Error('STALE')
      hints=data.result
    }
    if(!hints){
      if(!results.has(name))results.set(name,lookup(pin,name,signal))
      const result=await results.get(name)!
      hints={paths:result.items.filter(x=>x.path!==skip&&(x.kind===kind||!x.indexed&&isSourcePath(x.path))).map(x=>x.path),partial:result.truncated}
    }
    const paths=new Set(hints.paths)
    let partial=hints.partial
    const todo=paths.values()
    async function scan(){
      for(const path of todo){
        signal.throwIfAborted()
        try{await check(await read(path))}catch{signal.throwIfAborted();partial=true}
      }
    }
    await Promise.all(Array.from({length:Math.min(4,paths.size)},scan))
    return partial
  }
  const point=(file:FileEntry,h:Head)=>({path:file.name,line:h.line,column:h.column})
  async function bind(unit:Unit,call:Call){
    if(call.target)return {unit,head:call.target}
    const matches:{unit:Unit;head:Head}[]=[]
    const partial=await candidates(call.symbol,'declaration',unit.file.name,call,other=>{
      for(const head of other.plan.heads)
        if(importedTarget(unit.file,call,other.file,head))matches.push({unit:other,head})
    })
    if(!partial&&matches.length===1)return matches[0]
  }
  async function locate(node:Step){
    const p=node.head??node.edge
    if(!p?.line)return
    const unit=await read(p.path)
    const matches=(h:{line:number;column:number})=>h.line===p.line&&(!p.column||p.column===h.column)
    const heads=unit.plan.heads.filter(h=>h.name===node.symbol&&matches(h))
    const calls=unit.plan.rows.flatMap(row=>row.calls.filter(c=>c.symbol===node.symbol&&matches(c))
      .map(call=>({call,owner:row.head})))
    if(heads.length+calls.length!==1)return
    if(heads.length)return {unit,head:heads[0]}
    const {call,owner}=calls[0]
    const resolved=await bind(unit,call)
    if(resolved)return resolved
    // A call site has a lexical owner even when overload resolution fails.
    // Keep this branch anchored to the site, never to another same-name body.
    return {owner,unit,call}
  }
  return async (node:Step,dir:Direction):Promise<Branch>=>{
    const bound=await locate(node)
    if(!bound)return {children:[],notice:'尚未定位到具体实现'}
    if('owner' in bound){
      const {owner,unit,call}=bound
      const edge={path:unit.file.name,line:call.line,column:call.column}
      return dir==='in'?{children:[{symbol:owner.name,head:point(unit.file,owner),edge}],
        notice:'仅能确认此处的调用方，尚未定位到唯一实现'}:
        {children:[],notice:'此处是调用位置，尚未定位到唯一实现'}
    }
    const {unit,head}=bound
    const anchor=point(unit.file,head)
    const children:Step[]=[]
    if(dir==='in'){
      const local=async(u:Unit)=>{
        for(const row of u.plan.rows)for(const call of row.calls){
          if(call.symbol!==head.name)continue
          if(u===unit?call.target&&here(call.target,head):
             !call.target&&importedTarget(u.file,call,unit.file,head)){
            if(u!==unit){
              const resolved=await bind(u,call)
              if(resolved?.unit!==unit||!here(resolved.head,head))continue
            }
            children.push({symbol:row.head.name,head:point(u.file,row.head),edge:{path:u.file.name,line:call.line,column:call.column}})
          }
        }
      }
      await local(unit)
      const partial=await candidates(head.name,'call',unit.file.name,head,local)
      return {head:anchor,children,notice:partial?'仅显示已定位的调用':undefined}
    }
    const iface=interfaceAt(unit.file,head)
    if(iface){
      const collect=(other:Unit)=>{
        for(const h of other.plan.heads)if(h.name===head.name&&implementsMethod(unit.file,head,other.file,h))
          children.push({symbol:h.name,head:point(other.file,h),implementation:true})
      }
      collect(unit)
      const partial=await candidates(head.name,'declaration',unit.file.name,head,collect)
      return {head:anchor,children,notice:iface+' · 接口方法'+(children.length?'':' · 暂未找到实现')+(partial?'（有文件无法核对）':'')}
    }
    const body=unit.plan.rows.find(row=>here(row.head,head))
    if(!body)return {children,head:anchor,notice:'此处仅找到声明'}
    for(const call of body.calls){
      const edge={path:unit.file.name,line:call.line,column:call.column}
      children.push({symbol:call.symbol,edge,head:call.target&&point(unit.file,call.target)})
    }
    return {head:anchor,children}
  }
}

export function AtlasCalls({pin,site,symbol,visit}:TreeProps){
  const [history,save]=useState<Step[]>([])
  const [dir,set]=useState<Direction>('out')
  const focus=history.at(-1)??{symbol,head:site}
  return <CallTree key={JSON.stringify([pin.name,pin.commit,pin.branch,pin.url,stepKey(focus),dir])}
    pin={pin} focus={focus} dir={dir} direction={set} visit={visit}
    jump={node=>save(prev=>[...prev,node])} back={history.length?()=>save(prev=>prev.slice(0,-1)):undefined}/>
}

function CallTree({pin,focus,dir,direction,visit,jump,back}:{
  pin:Pin;focus:Step;dir:Direction;direction:(v:Direction)=>void;visit:TreeProps['visit']
  jump:(node:Step)=>void;back?:(()=>void)
}){
  const tree=useRef<Tree>(null)
  const viewport=useRef<HTMLDivElement>(null)
  const [treeHeight,resizeTree]=useState(0)
  useEffect(()=>{
    const pane=viewport.current
    if(!pane)return
    const measure=()=>resizeTree(pane.clientHeight)
    measure()
    const observer=new ResizeObserver(measure)
    observer.observe(pane)
    return ()=>observer.disconnect()
  },[])
  const [picked,pick]=useState('0')
  const [open,expand]=useState<string[]>(['0'])
  const [show,more]=useState(false)
  const [branches,setBranches]=useState(new Map<string,Branch>())
  const [tracing,trace]=useState(false)
  const run=useRef<((key:string,node:Step)=>Promise<Branch>)|undefined>(undefined)
  const turn=useRef(0)
  useEffect(()=>{
    const controller=new AbortController()
    const resolve=explorer(pin,controller.signal)
    const pending=new Map<string,Promise<Branch>>()
    run.current=(key,node)=>{
      if(!pending.has(key)){
        pending.set(key,resolve(node,dir).catch(()=>({children:[],notice:'未能读取调用位置'})).then(branch=>{
          if(!controller.signal.aborted)setBranches(old=>new Map(old).set(key,branch))
          return branch
        }))
      }
      return pending.get(key)!
    }
    void run.current('0',focus)
    return ()=>{controller.abort();turn.current++}
  },[])
  useEffect(()=>{
    const frame=requestAnimationFrame(()=>tree.current?.scrollTo({key:picked,align:'auto'}))
    return ()=>cancelAnimationFrame(frame)
  },[picked])
  const paths=new Map<string,Step[]>()
  const loops=new Set<string>()
  function build(key:string,path:Step[]):DataNode{
    const node=path[path.length-1]
    const branch=branches.get(key)
    const loop=path.slice(0,-1).some(prior=>stepKey(prior)===stepKey(node))
    if(loop)loops.add(key)
    paths.set(key,path)
    const point=branch?.head??node.head??node.edge
    const label=node.unknown?node.symbol:node.symbol+'()'
    return {key,title:<span className="treeTitle" title={point?.path}>
      <span>{label}</span><small>{loop?'循环':node.implementation?'实现 · ':''}{!loop&&point?.line?address(point):''}</small>
    </span>,isLeaf:loop||node.unknown||branch?.children.length===0,
    children:!loop&&open.includes(key)?branch?.children.map((child,i)=>build(key+'/'+i,[...path,child])):undefined}
  }
  const data=[build('0',[focus])]
  const path=paths.get(picked)??[focus]
  const node=path[path.length-1],parent=path[path.length-2]
  const current=branches.get(picked)
  const point=current?.head??node.head??(parent?undefined:node.edge)
  const hops=path.slice(1).filter(n=>!n.implementation).length
  function select(key:string){
    turn.current++
    trace(false)
    pick(key)
  }
  async function follow(){
    const ticket=++turn.current
    let key=picked
    const chain=path.slice()
    trace(true)
    try{
      while(ticket===turn.current&&run.current){
        const last=chain[chain.length-1]
        if(last.unknown)break
        const result=await run.current(key,last)
        if(ticket!==turn.current)return
        expand(prev=>prev.includes(key)?prev:[...prev,key])
        if(result.children.length!==1||result.notice)break
        const next=result.children[0]
        if(chain.some(item=>stepKey(item)===stepKey(next)))break
        chain.push(next)
        key+='/0'
        pick(key)
      }
    }finally{if(ticket===turn.current)trace(false)}
  }
  return <div className="callView">
    <div className="strip">
      <Button variant="ghost" size="icon" aria-label="返回上个起点" disabled={!back} onClick={back}><ArrowLeft/></Button>
      <Tabs.Root value={dir} onValueChange={d=>direction(d==='in'?'in':'out')}>
        <Tabs.List aria-label="调用方向">
          <Tabs.Trigger value="in" asChild><Button variant="ghost" size="sm">调用方</Button></Tabs.Trigger>
          <Tabs.Trigger value="out" asChild><Button variant="ghost" size="sm">被调用方</Button></Tabs.Trigger>
        </Tabs.List>
      </Tabs.Root>
      <div className="grow"/>
      <Button size="sm" variant="ghost" disabled={node.unknown||loops.has(picked)}
        onClick={()=>tracing?select(picked):void follow()}>{tracing?'停止追踪':'追到末端'}</Button>
      <Button variant="ghost" size="sm" onClick={()=>{select('0');expand(['0']);more(false)}}>收起</Button>
    </div>
    <div className="path">
      {path.length>4&&!show&&<Button size="sm" variant="ghost" onClick={()=>more(true)}>前 {path.length-3} 层</Button>}
      {path.map((x,i)=>path.length>4&&!show&&i<path.length-3?null:
        <Button key={i} size="sm" variant="ghost" onClick={()=>select(picked.split('/').slice(0,i+1).join('/'))}>
          {i>0&&<ChevronRight/>}{x.symbol}
        </Button>)}
      {show&&<Button size="sm" variant="ghost" onClick={()=>more(false)}>收起路径</Button>}
    </div>
    <div className="branches">
      <div className="treeBox">
        <div ref={viewport} className="treeViewport">
          {treeHeight>0&&<Tree ref={tree} height={treeHeight} itemHeight={32} virtual showIcon={false}
            switcherIcon={(p:{isLeaf?:boolean})=>p.isLeaf?null:<ChevronRight size={14}/>} selectedKeys={[picked]} expandedKeys={open}
            onExpand={(keys,info)=>{
              const key=String(info.node.key)
              select(info.expanded||picked.startsWith(key+'/')?key:picked)
              expand(keys.map(String))
              const child=paths.get(key)?.at(-1)
              if(info.expanded&&child)void run.current?.(key,child)
            }}
            onSelect={(_,info)=>{
              const key=String(info.node.key)
              select(key)
              const child=paths.get(key)?.at(-1)
              if(child&&!loops.has(key)){
                expand(prev=>prev.includes(key)?prev:[...prev,key])
                void run.current?.(key,child)
              }
            }} treeData={data}/>}
        </div>
        {open.some(key=>paths.has(key)&&!branches.has(key))&&<small role="status">查找中…</small>}
      </div>
      <div className="symbols">
        <small>{hops} 跳 · {dir==='in'?'调用方':'被调用方'}</small>
        <strong>{node.symbol}{node.unknown?'':'()'}</strong>
        {point?.line&&<Button variant="ghost" title={point.path} onClick={()=>visit(point.path,point.line!,node.symbol,point.column)}>
          <FileCode2/>{address(point)}
        </Button>}
        <Button disabled={!parent||node.unknown} variant="secondary" onClick={()=>jump({...node,head:current?.head??node.head})}>
          <CornerDownRight/>设为起点
        </Button>
        {parent&&node.edge?.line&&<>
          <small>调用位置 · {pin.commit.slice(0,8)}</small>
          <Button variant="ghost" title={node.edge.path} onClick={()=>visit(node.edge!.path,node.edge!.line!,dir==='in'?parent.symbol:node.symbol,node.edge!.column)}>
            {address(node.edge)}
          </Button>
          {!node.unknown&&<code>{dir==='in'?node.symbol:parent.symbol} → {dir==='in'?parent.symbol:node.symbol}</code>}
        </>}
        {current?.notice&&<small role="status">{current.notice}</small>}
        {current&&!current.children.length&&!current.notice&&<small>{dir==='in'?'当前版本没有可确认的调用方':'在此函数中未识别到调用'}</small>}
      </div>
    </div>
  </div>
}
