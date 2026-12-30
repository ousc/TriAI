import {useEffect,useState,type ReactNode} from 'react'
import {BookOpen,FolderSearch,GitBranch,MessageSquarePlus,Search} from 'lucide-react'
import AIChat from '@/components/kokonutui/ai-chat'
import AISuggestions from '@/components/kokonutui/ai-suggestions'
import {Button} from '@/preview/ui/button'
import type {Knowledge} from '../pages/architecture/knowledge'
import type {Destination} from '../pages/repositories/atlas/atlasModel'
import '../pages/assistant/Chat.css'

type Result=Destination&{excerpt:string}
type Props={snapshot?:Knowledge;ready:boolean;waiting:ReactNode;load:()=>void;visit:(d:Destination)=>void}

function Results({snapshot,text,visit}:{snapshot:Knowledge;text:string;visit:Props['visit']}){
  const [results,set]=useState<Result[]>()
  const [limit,more]=useState(10)
  useEffect(()=>{
    const key=text.trim().toLowerCase()
    const terms:string[]=key.match(/[a-z0-9_]+|[\u3400-\u9fff]+/g)??[]
    const files=Object.keys(snapshot.texts)
    let cursor=0
    const hits:Result[]=[]
    function read(){
      const start=performance.now()
      while(cursor<files.length){
        const id=files[cursor++],body=snapshot.texts[id]
        const [repo,commit,...rest]=id.split('/'),path=rest.join('/')
        const content=body.toLowerCase()
        let at=content.indexOf(key)
        const name=(repo+'/'+path).toLowerCase()
        if(at<0&&!name.includes(key)&&terms.length&&terms.every(t=>content.includes(t)||name.includes(t))){
          at=content.indexOf(terms.find(t=>content.includes(t))??'')
        }
        if(at>=0||name.includes(key)){
          const pos=Math.max(0,at)
          const line=1+(body.slice(0,pos).match(/\n/g)?.length??0)
          const excerpt=body.slice(Math.max(pos-52,body.lastIndexOf('\n',pos-1)+1),pos+115).split('\n')[0]
          hits.push({repo,commit,path,line,excerpt})
        }
        if(performance.now()-start>=12){timer=window.setTimeout(read,0);return}
      }
      set(hits)
    }
    let timer=window.setTimeout(read,0)
    return ()=>window.clearTimeout(timer)
  },[text,snapshot])
  if(!results)return <span role="status">正在检索代码和文档…</span>
  if(!results.length)return <p>已收录的原文中没有找到匹配项，试试符号名或关键词。</p>
  return <div className="public-results">
    <strong>找到 {results.length.toLocaleString()} 个匹配文件</strong>
    {results.slice(0,limit).map(hit=><Button key={hit.repo+'/'+hit.commit+'/'+hit.path} variant="ghost" onClick={()=>visit(hit)}>
      <span>{hit.repo} / {hit.path} · L{hit.line}</span><small>{hit.excerpt}</small>
    </Button>)}
    {limit<results.length&&<Button variant="outline" onClick={()=>more(limit+10)}>显示更多</Button>}
  </div>
}

export function PublicChat({snapshot,ready,waiting,load,visit}:Props){
  const [prompts,set]=useState<string[]>([])
  const [draft,write]=useState<{prompt:string}>()
  useEffect(()=>{if(ready&&prompts.length)load()},[ready,prompts])
  return <div className="design-chat ask-thread">
    {!!prompts.length&&<div className="conversation-actions"><Button variant="ghost" size="icon" aria-label="新对话" onClick={()=>{set([]);write({prompt:''})}}><MessageSquarePlus/></Button></div>}
    <AIChat className="ask-chat" messages={prompts.flatMap((text,i)=>[
      {id:'q'+i,role:'user' as const,text},{id:'r'+i,role:'assistant' as const,text:'知识库检索'}
    ])} draft={draft} empty={<AISuggestions greeting="今天想了解什么？" suggestions={[
      {label:'检查索引',text:'索引',icon:<FolderSearch/>},
      {label:'追踪调用链',text:'调用链',icon:<GitBranch/>},
      {label:'核对文档',text:'文档',icon:<BookOpen/>},
    ]} onSend={prompt=>{write({prompt});document.querySelector<HTMLTextAreaElement>('.public-workspace textarea')?.focus()}}/>}
      placeholder="询问代码、文档或调用关系…"
      controls={<div className="draft-actions"><Search size={15}/>知识库检索</div>}
      renderReply={message=>snapshot?<Results snapshot={snapshot} text={prompts[Number(message.id.slice(1))]} visit={visit}/>:waiting}
      onSend={text=>{if(text.trim())set(old=>[...old,text.trim()])}} onStop={()=>{}}/>
  </div>
}
