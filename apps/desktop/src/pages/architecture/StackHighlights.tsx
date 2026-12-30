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
  const layer=model.layers.flat()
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
      const role=h&&[...h.nodes.values()].find(n=>n.path===folder&&n.role!==folder&&n.role!==n.name)?.role
      offer({source,kind:'code',title:feature.name,description:role||feature.kind+(folder?' · '+folder:'')})
    }
    for(const feature of [...model.interfaces,...model.tools,...model.libraries??[]]){
      for(const source of feature.sources){
        const command=feature.kind==='文档示例命令'||source.label==='命令示例'
        if(command&&/\b(clean|purge|delete|remove|reset|uninstall)\b/i.test(source.text))continue
        if(command||feature.kind==='命令行入口'||model.interfaces.includes(feature)||model.libraries?.includes(feature))
          offer({title:feature.name,description:command?'文档中的命令示例':feature.kind,source,
            kind:command||feature.kind==='命令行入口'?'command':model.interfaces.includes(feature)?'interface':'dependency'})
      }
    }
  }
  // Only descend from this level. A reference inherited from a directory
  // doesn't demonstrate an implementation or a document chapter.
  const queue=layer.slice()
  const visited=new Set<string>()
  for(const item of queue){
    if(visited.has(item.id))continue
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
    const outline=document?role.split(' / ').filter(Boolean):[]
    offer({kind:document?'document':'component',title:item.name,source,id:visible.has(item.id)?item.id:undefined,
      description:document?'章节提纲':role.length>58||role.startsWith('声明的')||role.includes(' · ')?item.kind:role||item.kind,
      outline:outline.length>1?outline:undefined})
  }
  // Prefer different kinds of evidence. A documentation-only repository
  // can instead show several independently anchored chapters.
  const order=['code','document','interface','command','component','dependency']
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
      return <article key={source.path+'#'+source.line}>
        <Icon aria-hidden size={20}/>
        <h3 title={card.title}>{card.title}</h3>
        <p title={card.description}>{clean(card.description)}</p>
        <div className="cs-sample">
          <div title={source.path}>{source.path.split('/').at(-1)} · L{source.line}</div>
          {card.outline?<ol>{card.outline.slice(0,4).map((part,i)=><li key={i}>{clean(part)}</li>)}</ol>:
            <pre>{(/\.(md|rst|markdown)$/i.test(source.path)&&card.kind!=='command'?clean(source.text):source.text.trim()).slice(0,600)}</pre>}
        </div>
        <footer>
          <Button variant="ghost" title={source.path} onClick={()=>onOpen(source)}>查看来源 <ArrowUpRight/></Button>
          {id&&<Button variant="ghost" onClick={()=>select(id)}>查看组件</Button>}
        </footer>
      </article>
    })}
  </section>
}
