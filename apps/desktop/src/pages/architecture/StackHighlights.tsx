import {useMemo} from 'react'
import {ArrowUpRight,BookOpen,Box,CodeXml,Layers3,Terminal} from 'lucide-react'
import {Button} from '@/preview/ui/button'
import type {StackModel,StackSource} from './stackModel'
import './stack-highlights.css'

type Props={model:StackModel;onOpen:(source:StackSource)=>void;onFile?:(path:string)=>void;select:(id:string)=>void}
type Highlight={title:string;description:string;source:StackSource;kind:string;id?:string;outline?:string[]}
const glyph={code:CodeXml,document:BookOpen,command:Terminal,interface:CodeXml,dependency:Layers3,component:Box}

function highlights(model:StackModel){
  const cards:Highlight[]=[]
  const h=model.hierarchy
  const layer=[...model.layers.flat(),...model.unplaced??[]]
  const visible=new Set(layer.map(x=>x.id))
  const overview=!h||h.roots.every(id=>visible.has(id))
  const seen=new Set<string>()
  const candidates=new Map<string,Highlight[]>()
  function offer(card:Highlight){
    const s=card.source
    if(!s.path||!s.line||!s.text.trim()||s.repo!==model.repo||s.commit!==model.commit)return
    const key=s.path+'\0'+s.line
    if(seen.has(key))return
    seen.add(key)
    const group=candidates.get(card.kind)??[]
    group.push(card)
    candidates.set(card.kind,group)
  }
  if(overview){
    for(const feature of model.samples??[]){
      const source=feature.sources[0]
      const folder=source.path.split('/').slice(0,-1).join('/')
      offer({source,kind:'code',title:feature.name,description:feature.kind+(folder?' · '+folder:'')})
    }
    for(const feature of [...model.interfaces,...model.tools,...model.libraries??[]]){
      for(const source of feature.sources){
        if(/^(?:extern\s+"C"|foreign)\s*\{?\s*$/.test(source.text.trim())||['语言链接','外部函数声明'].includes(feature.kind)&&/^(?:extern\s+"C"|foreign)$/.test(feature.name))continue
        if(feature.kind==='导出声明'&&!/\)\s*(?:const\s*)?;\s*$/.test(source.text))continue
        const command=feature.kind==='文档示例命令'||source.label==='命令示例'
        if(command&&/\b(clean|purge|delete|remove|reset|uninstall)\b/i.test(source.text))continue
        if(command||feature.kind==='命令行入口'||model.interfaces.includes(feature)||model.libraries?.includes(feature))
          offer({title:feature.name,description:command?'文档中的命令示例':/^\s*package\s/.test(source.text)?'包声明':feature.kind,source,
            kind:command||feature.kind==='命令行入口'?'command':model.interfaces.includes(feature)?'interface':'dependency'})
      }
    }
  }
  // Only descend from this level. A reference inherited from a directory
  // doesn't demonstrate an implementation or a document chapter.
  const queue=layer.slice().sort((a,b)=>b.dependencies.length-a.dependencies.length||b.files.length-a.files.length)
  const visited=new Set<string>()
  for(const item of queue){
    if(visited.has(item.id)||item.kind==='辅助材料'||item.role.startsWith('测试与示例'))continue
    visited.add(item.id)
    for(const child of h?.nodes.get(item.id)?.children??[]){
      const node=h?.nodes.get(child)
      if(node)queue.push(node)
    }
    const category=h?.nodes.get(item.id)?.category
    if(item.kind==='目录'||h&&category!=='component'&&category!=='package')continue
    const source=item.sources.find(s=>!s.label?.startsWith('目录')&&s.text.trim())
    if(!source)continue
    const document=item.kind==='文档'
    const role=item.role.replace(/^所在目录 · /,'')
    const outline=document?role.split(' / ').filter(value=>value&&clean(value)!==clean(item.name)):[]
    if(document&&!outline.length)continue
    offer({kind:document?'document':'component',title:item.name,source,id:visible.has(item.id)?item.id:undefined,
      description:document?'章节提纲':role.length>58||role.startsWith('声明的')||role.includes(' · ')?item.kind:role||item.kind,
      outline:outline.length>0?outline:undefined})
  }
  // Prefer different kinds of evidence. A documentation-only repository
  // can instead show several independently anchored chapters.
  const order=['document','interface','command','code','component','dependency']
  if(candidates.has('document'))candidates.delete('code')
  candidates.get('interface')?.sort((a,b)=>Number(b.description==='导出声明')-Number(a.description==='导出声明')||
    Number(a.description==='包声明')-Number(b.description==='包声明')||b.source.text.length-a.source.text.length)
  for(const unique of [true,false])for(let n=0;n<3;n++)for(const key of order){
    const card=candidates.get(key)?.[n]
    if(card&&cards.length<3&&!cards.some(x=>x.title===card.title||unique&&x.source.path===card.source.path))cards.push(card)
  }
  return cards
}

function clean(text:string){
  return text.replace(/:en\{[^}]*\}:?/g,'').replace(/\[([^\]]+)\]\([^)]+\)/g,'$1')
    .replace(/^\s*(?:>|#+|[-*])\s*/gm,'').replace(/[\x60*]/g,'').trim()
}

export function StackHighlights({model,onOpen,select}:Props){
  const cards=useMemo(()=>highlights(model),[model])
  if(!cards.length)return null
  return <section className="cs-highlights" aria-label="仓库内容">
    {cards.map(card=>{
      const {source,id}=card
      const Icon=glyph[card.kind as keyof typeof glyph]
      return <div className="cs-highlight" key={source.path+'#'+source.line}>
        <Icon aria-hidden size={20}/>
        <div className="cs-highlight-title" title={card.title}>{card.title}</div>
        <div className="cs-excerpt" title={card.description}>{clean(card.description)}</div>
        <div className="cs-sample">
          <div title={source.path}>{source.path.split('/').at(-1)} · L{source.line}</div>
          {card.outline?<ol>{card.outline.slice(0,4).map((part,i)=><li key={i}>{clean(part)}</li>)}</ol>:
            <div className="cs-preview-snippet">{(/\.(md|rst|markdown)$/i.test(source.path)&&card.kind!=='command'?clean(source.text):source.text.trim()).slice(0,600)}</div>}
        </div>
        <div className="cs-links">
          <Button variant="ghost" title={source.path} onClick={()=>onOpen(source)}>查看来源 <ArrowUpRight/></Button>
          {id&&<Button variant="ghost" onClick={()=>select(id)}>查看组件</Button>}
        </div>
      </div>
    })}
  </section>
}
