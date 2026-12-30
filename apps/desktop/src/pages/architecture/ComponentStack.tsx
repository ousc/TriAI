import {StackHighlights} from './StackHighlights'
import {useMemo,useState,useRef,useEffect,useId,type ReactNode,type CSSProperties} from 'react'
import {BookOpen,Blocks,Maximize2,Minimize2,ChevronLeft,ChevronRight,ArrowUpRight,Terminal,Plug,Box,CodeXml,Component,Layers3,Search,X} from 'lucide-react'
import {Button} from '@/preview/ui/button'
import {Input} from '@/preview/ui/input'
import {stackLevel,type StackModel,type StackSource} from './stackModel'
import './component-stack.css'

type Item = StackModel['layers'][number][number]
type OpenFile=(path:string)=>void
type Open = (source:StackSource)=>void
type Review={renderReview?:(item:Item)=>ReactNode}
function compact(name:string,max=20){
  const chars=Array.from(name)
  return chars.length>max?chars.slice(0,max/2).join('')+'…'+chars.slice(-max/2).join(''):name
}

function isExample(item:Item){
  return item.role.startsWith('测试与示例')||item.sources.length>0&&item.sources.every(s=>
    /(?:^|\/)(?:(?:unit|system|integration)?tests?|examples?|samples?|fixtures|testdata|benchmarks?|mock)(?:\/|$)/i.test(s.path))
}

function indexStack(model:StackModel){
  const byId=new Map<string,Item>(),incoming=new Map<string,Set<string>>()
  model.layers.forEach(layer=>layer.forEach(item=>{
    byId.set(item.id,item)
    for(const to of item.dependencies){
      if(!incoming.has(to))incoming.set(to,new Set())
      incoming.get(to)!.add(item.id)
    }
  }))
  for(const item of model.unplaced??[])byId.set(item.id,item)
  const weight=(x:Item)=>x.kind==='辅助材料'?-10:isExample(x)?-8:x.kind==='文档'?Number(/[\u3400-\u9fff]/.test(x.name)):
    x.kind==='目录'&&(x.name.startsWith('.')||x.id==='root')?-1:
    x.kind==='包组'?5:model.hierarchy?.nodes.get(x.id)?.children.length?4:
    x.role.startsWith('所在目录')?2:x.kind==='目录'?0:1
  const ranked=[...byId.values()].sort((a,b)=>
    weight(b)-weight(a)||((incoming.get(b.id)?.size??0)+b.dependencies.length)-((incoming.get(a.id)?.size??0)+a.dependencies.length)
    ||b.files.length-a.files.length||b.sources.length-a.sources.length||a.sources[0]?.path.localeCompare(b.sources[0]?.path??'')||a.name.localeCompare(b.name))
  const rank=new Map(ranked.map((item,i)=>[item.id,i]))
  const rows=model.layers.map(row=>row.filter(item=>item.kind!=='辅助材料')
    .sort((a,b)=>rank.get(a.id)!-rank.get(b.id)!)).filter(row=>row.length>0)
  const unplaced=ranked.filter(x=>x.kind==='辅助材料'||model.unplaced?.some(y=>y.id===x.id))
  return {byId,incoming,ranked,rows,unplaced,conditions:model.conditionalLinks??[]}
}

function LinkEvidence({links,id,onOpen}:{links:NonNullable<StackModel['conditionalLinks']>;id:string;onOpen:Open}){
  const matches=links.filter(link=>link.source===id||link.target===id)
  if(!matches.length)return null
  return <details className="cs-links" key={id}>
    <summary>条件链接声明</summary>
    {matches.map((link,i)=><section key={i}>
      <strong>{link.name}</strong>
      {link.sources.map((source,j)=><Button variant="ghost" key={j} onClick={()=>onOpen(source)} title={source.text}>
        <span>{source.label??source.path}</span><small>{compact(source.path,20)} · L{source.line}</small><ArrowUpRight/></Button>)}
    </section>)}
  </details>
}

function Details({item,index,select,onOpen,onFile,renderReview}:Review & {onFile?:OpenFile;item:Item;index:ReturnType<typeof indexStack>;select:(id:string)=>void;onOpen:Open}){
  const [query,search]=useState('')
  const matching=useMemo(()=>index.ranked.filter(x=>
    [x.name,x.kind,x.role].some(s=>s?.toLowerCase().includes(query.trim().toLowerCase()))),[index,query])
  const [count,more]=useState(32)
  const [sourceCount,show]=useState(20)
  const [filesShown,showFiles]=useState(24)
  const related=[...item.dependencies.map(id=>({id,verb:'依赖'})),
    ...Array.from(index.incoming.get(item.id)??[],id=>({id,verb:'被依赖'}))]
  return <div className="cs-detail">
    <div>
      <h4><Component/>全部组件 <small>{index.ranked.length.toLocaleString()}</small></h4>
      <label className="cs-find"><Search/><Input value={query} aria-label="查找组件" placeholder="查找组件" onChange={e=>{search(e.target.value);more(32)}}/>
      {query&&<Button variant="ghost" size="icon-xs" onClick={()=>{search('');more(32)}} aria-label="清空查找"><X/></Button>}</label>
      <div className="cs-scroll">
        {matching.slice(0,count).map(x=><Button variant="ghost" key={x.id} aria-pressed={item===x} title={x.name+' · '+x.role} onClick={()=>select(x.id)}>
          <span>{x.name}</span><small>{x.kind}</small></Button>)}
        {matching.length>count&&<Button variant="ghost" onClick={()=>more(count+64)}>加载更多</Button>}
        {!matching.length&&<p>没有匹配的组件</p>}
      </div>
    </div>
    <div>
      <h4><Layers3/><span title={item.name}>{item.name}</span></h4>
      <div className="cs-scroll" key={item.id}>
        <p>{item.role.replace(/^所在目录 · /,'')||item.kind}</p>
        {renderReview?.(item)}
        <LinkEvidence links={index.conditions} id={item.id} onOpen={onOpen}/>
        {related.map(({id,verb},i)=>{
          const peer=index.byId.get(id)
          return peer&&<Button key={i} variant="ghost" onClick={()=>select(id)} title={peer.name}>
            <small>{verb}</small><span>{peer.name}</span><ArrowUpRight/></Button>
        })}
        {!!item.files.length&&<details><summary>{item.files.length.toLocaleString()} 个成员文件</summary>
          {item.files.slice(0,filesShown).map((f,n)=>onFile
            ?<Button key={n} variant="ghost" title={f} onClick={()=>onFile(f)}><span>{f}</span><ArrowUpRight/></Button>
            :<code key={n}>{f}</code>)}
          {item.files.length>filesShown&&<Button variant="ghost" onClick={()=>showFiles(filesShown+48)}>加载更多文件</Button>}</details>}
      </div>
    </div>
    <div>
      <h4><CodeXml/>来源 <small>{item.sources.length.toLocaleString()}</small></h4>
      <div className="cs-scroll" key={item.id}>
        {item.sources[0]?.text&&<pre>{item.sources[0].text.slice(0,500)}</pre>}
        {item.sources.slice(0,sourceCount).map((source,i)=><Button key={i} variant="ghost" onClick={()=>onOpen(source)} title={source.path}>
          <span>{compact(source.path,32)}</span><small>L{source.line}</small><ArrowUpRight/></Button>)}
        {item.sources.length>sourceCount&&<Button variant="ghost" onClick={()=>show(sourceCount+32)}>加载更多</Button>}
        {!item.sources.length&&<p>没有可定位的来源</p>}
      </div>
    </div>
  </div>
}

function ToolIcon({name}:{name:string}){
  switch(name.toLowerCase()){
    case 'c++':case 'c':return <svg viewBox="0 0 32 32" aria-hidden>
      <path fill="#629dd2" d="M16 0L30 8V24L16 32L2 24V8Z"/>
      <path fill="#00559d" d="M2 24L30 8V24L16 32Z"/>
      <path fill="#003767" d="M16 16L30 24L16 32L2 24Z"/>
      <path stroke="#fff" strokeWidth="4" fill="none" d="M20 12a7.5 7.5 0 1 0 0 8"/>
      {name==='C++'&&<path stroke="#fff" strokeWidth="1.4" d="M19 16h5m-2.5-2.5v5M25 16h5m-2.5-2.5v5"/>}
    </svg>
    case 'cmake':return <svg viewBox="0 0 32 32" aria-hidden>
      <path fill="#175b93" d="M1 30L15 1V19Z"/><path fill="#c7282e" d="M16 1L31 30L16 19Z"/>
      <path fill="#2d9856" d="M3 30L15 20L29 30Z"/>
    </svg>
    case 'typescript':case 'javascript':return <svg viewBox="0 0 32 32" aria-hidden>
      <rect width="32" height="32" rx="3" fill={name==='TypeScript'?'#3178c6':'#f7df1e'}/>
      <text x="7" y="28" fill={name==='TypeScript'?'white':'black'} fontSize="18" fontWeight="bold">{name==='TypeScript'?'TS':'JS'}</text>
    </svg>
    default:return <CodeXml/>
  }
}

function FeatureList({items,tools=false,onOpen,label}:{items:StackModel['tools'];tools?:boolean;onOpen:Open;label?:string}){
  const [expanded,expand]=useState(false)
  const Icon=tools?Terminal:label?Box:Plug
  if(!items.length)return null
  const count=tools?4:label?3:2
  const visible=expanded?items:items.slice(0,count)
  return <section className="cs-features" data-tools={tools}>
    <h4><Icon/>{label??(tools?'工具与语言':'对外接口')}</h4>
    <div>{visible.map(({name,kind,sources},i)=>{
      const source=sources[0]
      if(!source)return null
      return <Button key={name+i} variant="ghost" aria-label={kind+' · '+name} onClick={()=>onOpen(source)}
        title={kind+' · '+name+' · '+source.path+' · L'+source.line}>
        {tools&&<ToolIcon name={name}/>}<span>{name}</span>
      </Button>
    })}{items.length>count&&<Button variant="ghost" className="cs-next" onClick={()=>expand(!expanded)}
      aria-expanded={expanded} aria-label={expanded?'收起':'展开全部'}>{expanded?'收起':'+'+(items.length-count)}</Button>}</div>
  </section>
}

// The grid is a collapsed container glyph. Only the model's children define
// membership. Its faces never stand for guessed links or counts.
function Cube({open,tone,branch,name,layered}:{open:boolean;tone:number;branch:boolean;name:string;layered:boolean}){
  const id=useId()
  const cells=branch?3:1
  const size=125/cells
  const step=size*(layered?.38:.54)
  const depth=layered?(branch?22:44):branch?size*1.03:46
  const color=['#b2e8da','#bad7fd','#ffd1a5','#ddd5f4'][tone%4]
  const pieces=[]
  for(let z=cells-1;z>=0;z--)for(let i=0;i<cells;i++)for(let j=0;j<cells;j++){
    if(i!==cells-1&&j!==cells-1&&z>0)continue
    const x=154+(i-j)*size
    const y=(layered?(branch?12:24):branch?14:68)+(i+j)*step+z*depth
    const style={'--dx':(i-j)*9+'px','--dy':((i+j-2)*4+(z-1)*14)+'px'} as CSSProperties
    pieces.push(<g key={i+':'+j+':'+z} transform={`translate(${x} ${y})`}>
      <g className="cs-piece" style={style}>
        <path fill={`url(#${id}-cap)`} d={`M0 0l${size} ${step} -${size} ${step} -${size} -${step}Z`}/>
        <path fill={`url(#${id}-left)`} d={`M0 ${2*step}l-${size} -${step}v${depth}l${size} ${step}Z`}/>
        <path fill={`url(#${id}-right)`} d={`M0 ${2*step}l${size} -${step}v${depth}l-${size} ${step}Z`}/>
      </g>
    </g>)
  }
  return <svg className="cs-cube" viewBox={layered?"0 0 308 183":"0 0 308 306"} data-opening={open} aria-hidden>
    <defs>
      <linearGradient id={id+'-cap'} x2=".8" y2="1"><stop stopColor="#fafbf8"/><stop offset="1" stopColor={color}/></linearGradient>
      <linearGradient id={id+'-left'} x2="1" y2=".2"><stop stopColor={color}/><stop offset="1" stopColor="#b1babb"/></linearGradient>
      <linearGradient id={id+'-right'} x2=".8" y2="1"><stop stopColor="#758087"/><stop offset="1" stopColor="#454e55"/></linearGradient>
    </defs>
    {!layered&&<path d="M22 217L154 147 286 217 154 288Z" fill="#382e2211"/>}
    {pieces}
    <g className="cs-label" transform={layered?'translate(216 117) skewY(-20.8)':branch?'translate(216 154) skewY(-28.37)':'translate(216 193) skewY(-28.37)'}>
      <rect x="-58" y="-15" width="116" height="33" rx="4" fill="#384048"/>
      <text y="7" fill="white" fontSize="16" fontWeight="500" fontFamily="monospace" textAnchor="middle">{compact(name,/[^\x00-\x7f]/.test(name)?4:10)}</text>
    </g>
  </svg>
}

function responsibilityCards(model:StackModel,item:Item){
  const nodes=model.hierarchy?.nodes
  const queue=nodes?.get(item.id)?.children.slice()??[]
  const cards:Item[]=[]
  const visited=new Set<string>()
  for(let i=0;i<queue.length&&cards.length<2;i++){
    const node=nodes?.get(queue[i])
    if(!node||visited.has(node.id))continue
    visited.add(node.id)
    queue.push(...node.children)
    if(!node.sources.length||!node.role||node.role===node.name||node.role===node.path||isExample(node))continue
    if(!node.role.startsWith('所在目录')&&!node.sources.some(s=>s.label?.includes('说明')))continue
    const plain=node.role.replace(/^所在目录 · /,'')
    if(plain!==item.role.replace(/^所在目录 · /,'')&&!cards.some(c=>c.role===node.role))cards.push(node)
  }
  return cards
}

function Shelf({items,model,select,onOpen,layered,row}:{items:Item[];layered:boolean;row:number;model:StackModel;select:(id:string)=>void;onOpen:Open}){
  const track=useRef<HTMLDivElement>(null)
  const [opening,animate]=useState('')
  const [bounds,setBounds]=useState({start:true,end:true})
  useEffect(()=>{
    const el=track.current!
    const update=()=>setBounds({start:el.scrollLeft<5,end:el.scrollLeft+el.clientWidth>=el.scrollWidth-5})
    const observer=new ResizeObserver(update)
    observer.observe(el)
    el.addEventListener('scroll',update)
    return ()=>{observer.disconnect();el.removeEventListener('scroll',update)}
  },[items])
  useEffect(()=>{
    if(!opening)return
    const timer=setTimeout(()=>{select(opening);animate('')},matchMedia('(prefers-reduced-motion: reduce)').matches?0:220)
    return ()=>clearTimeout(timer)
  },[opening,select])
  function move(direction:number){
    const el=track.current!
    el.scrollBy({left:direction*el.clientWidth*.9,behavior:matchMedia('(prefers-reduced-motion: reduce)').matches?'instant':'smooth'})
  }
  // Use a distinguishing phrase when adjacent document titles share the
  // same prefix and suffix and would otherwise abbreviate identically.
  const labels=items.map(({name})=>compact(name,/[^\x00-\x7f]/.test(name)?4:10))
  const duplicates=new Set<string>()
  const seen=new Set<string>()
  for(const text of labels){
    if(seen.has(text))duplicates.add(text)
    seen.add(text)
  }
  return <div className="cs-rail" data-level={Array.from(new Set(items.map(item=>item.levelBasis))).join(' ')}>
    {!bounds.start&&<Button variant="ghost" className="cs-step" onClick={()=>move(-1)} aria-label="上一组同级组件"><ChevronLeft/></Button>}
    <div ref={track} className="cs-track" aria-label={items.length+' 个同级组件'} data-pair={items.length===2&&!layered} data-layout={layered||items.length!==2?"tiers":"overview"} data-solo={items.length===1}>
      {items.map((item,i)=>{
        const count=model.hierarchy?.nodes.get(item.id)?.children.length??0
        const role=item.role.replace(/^所在目录 · /,'')
        const headline=role.startsWith('声明的')||role.startsWith('源码中出现的')||role===item.name||role===model.hierarchy?.nodes.get(item.id)?.path
          ?item.kind:role
        const notes=items.length===1||(!layered&&items.length===2)?responsibilityCards(model,item):[]
        const topics=[...new Set(model.hierarchy?.nodes.get(item.id)?.children.map(id=>model.hierarchy?.nodes.get(id)?.name).filter(Boolean))]
        const choose=()=>count?animate(item.id):select(item.id)
        const right=items.length===1?row%2!==0:i%2!==0
        const solo=items.length===1
        return <div key={item.id} className="cs-panel" data-right={right}>
          {(layered||items.length!==2)&&<svg className="cs-leader" viewBox={solo?'0 0 1160 180':'0 0 580 180'} preserveAspectRatio="none" aria-hidden>
            <path d={solo?'M242 61 C330 61 325 104 475 104':'M242 61 C276 61 275 104 335 104'} fill="none" stroke="currentColor" strokeWidth="1.5"/>
            {solo&&notes.length>0&&<path d="M918 119 C825 119 835 99 685 99" fill="none" stroke="currentColor" strokeWidth="1.5"/>}
          </svg>}
          {solo&&notes.length>0&&<Button variant="ghost" className="cs-caption cs-other" title={notes[0].role}
            onClick={()=>onOpen(notes[0].sources.find(s=>s.label?.includes('说明'))??notes[0].sources[0])}>
            <strong><BookOpen/>{notes[0].name}<ArrowUpRight/></strong>
            <div>{notes[0].role.replace(/^所在目录 · /,'')}</div>
          </Button>}
          <Button variant="ghost" className="cs-system" title={item.name+' · '+role}
          aria-label={item.name} onClick={choose}>
          <Cube name={duplicates.has(labels[i])?item.name.split(/(?:->|→)/).at(-1)!.trim().split(/\s/)[0]||item.name:item.name} tone={i+row} layered={layered} open={opening===item.id} branch={count>0}/>
          </Button>
          <div className="cs-notes">
            <Button variant="ghost" className="cs-caption" title={[item.levelLabel,role].filter(Boolean).join(' · ')} onClick={choose}>
            <strong><Component/>{item.name}<ChevronRight/></strong>
            {item.levelBasis==='conditional'&&<small>{item.levelLabel}</small>}
            {headline!==item.kind&&<div>{headline}</div>}
            {headline===item.kind&&!!topics?.length&&<small>{topics.slice(0,3).join(' · ')}{topics.length>3?' …':''}</small>}
            </Button>
            {!solo&&notes.map((note,j)=><Button key={note.id} variant="ghost" className="cs-caption cs-subtopic"
              title={note.role} onClick={()=>onOpen(note.sources.find(s=>s.label?.includes('说明'))??note.sources[0])}>
              <strong>{j?<Blocks/>:<BookOpen/>}{note.name}</strong>
              <div>{note.role.replace(/^所在目录 · /,'')}</div>
            </Button>)}
          </div>
        </div>
      })}
    </div>
    {!bounds.end&&<Button variant="ghost" className="cs-step cs-next-row" onClick={()=>move(1)} aria-label="下一组同级组件"><ChevronRight/></Button>}
  </div>
}

type StackProps=Review & {model:StackModel;onOpen:Open;onFile?:OpenFile}
export function ComponentStack(props:StackProps){
  return <StackBrowser key={props.model.repo+'@'+props.model.commit} {...props}/>
}
function StackBrowser({model,onOpen,onFile,renderReview}:StackProps){
  const [trail,visit]=useState<string[]>([])
  const [expanded,expand]=useState(false)
  useEffect(()=>{
    if(!expanded)return
    const close=(event:KeyboardEvent)=>{if(event.key==='Escape'&&!event.defaultPrevented)expand(false)}
    window.addEventListener('keydown',close)
    return ()=>window.removeEventListener('keydown',close)
  },[expanded])
  const host=useRef<HTMLDivElement>(null)
  useEffect(()=>{
    if(host.current)host.current.scrollTop=0
    if(trail.length)host.current?.querySelector('.cs-crumb')?.scrollIntoView({block:'nearest'})
  },[trail])
  const [selected,set]=useState('')
  const current=trail.at(-1)
  const level=useMemo(()=>current?stackLevel(model,current):model,[model,current])
  const index=useMemo(()=>indexStack(level),[level])
  const item=index.byId.get(selected)
  const parent=current?model.hierarchy?.nodes.get(current):undefined
  const {summary,summarySource}=model
  const details=useRef<HTMLDivElement>(null)
  function drill(id:string){
    if(model.hierarchy?.nodes.get(id)?.children.length){
      set('')
      visit([...trail,id])
    }else{
      set(id)
      requestAnimationFrame(()=>details.current?.scrollIntoView({block:'nearest'}))
    }
  }
  const tools=useMemo(()=>[...model.tools].sort((a,b)=>{
    const priority=(x:StackModel['tools'][number])=>x.kind==='源码语言'?0:x.kind==='构建工具'?1:2
    return priority(a)-priority(b)
  }),[model])
  return <div ref={host} className="cs-host" data-expanded={expanded}>
    <div className="cs-fullscreen">
      <Button size="sm" variant="outline" onClick={()=>expand(!expanded)}>
        {expanded?<Minimize2/>:<Maximize2/>}{expanded?'退出全屏':'全屏'}
      </Button>
    </div>
    <div className="cs-sheet">
      <header>
        <h2>{model.repo}</h2>
        {summary&&<p>{summary}{summarySource&&<Button variant="ghost" aria-label="查看仓库说明" onClick={()=>onOpen(summarySource)}><ArrowUpRight/></Button>}</p>}
        {(trail.length>0||selected)&&<div className="cs-crumb" role="navigation" aria-label="架构层级">
          <Button variant="ghost" onClick={()=>{visit([]);set('')}}>总览</Button>
          {trail.map((id,i)=><Button key={id} variant="ghost" onClick={()=>{visit(trail.slice(0,i+1));set('')}}>
            <ChevronRight/>{model.hierarchy?.nodes.get(id)?.name}</Button>)}
        </div>}
        {parent&&parent.sources.length>0&&<div><Button variant="ghost" onClick={()=>onOpen(parent.sources[0])}>查看来源<ArrowUpRight/></Button></div>}
        {current&&<LinkEvidence links={index.conditions} id={current} onOpen={onOpen}/>}
      </header>
      {(tools.length>0||model.interfaces.length>0)&&<div className="cs-overview">
        <FeatureList items={tools} tools onOpen={onOpen}/>
        <FeatureList items={model.interfaces} onOpen={onOpen}/>
      </div>}
      <div className="cs-scene" aria-label="组件分布" data-basis={level.basis}>
        {index.rows.map((row,n)=><Shelf key={(current??model.repo)+n} row={n} layered={index.rows.length>1}
          items={row} model={level} select={drill} onOpen={onOpen}/>)}
        {!index.ranked.length&&<p>当前版本没有可定位的组件</p>}
        {!!index.unplaced.length&&<div className="cs-extra">
          {index.unplaced.map(x=><Button key={x.id} variant="ghost" onClick={()=>drill(x.id)}>{x.name}<ChevronRight/></Button>)}
        </div>}
      </div>
      {!item&&<StackHighlights model={level} onOpen={onOpen} select={drill} onFile={onFile}/>}
      <div ref={details}>{item&&<Details item={item} index={index} select={set} onOpen={onOpen} onFile={onFile} renderReview={renderReview}/>}</div>
    </div>
  </div>
}
