import {lazy,Suspense,useRef,useState} from 'react'
import {FileUp} from 'lucide-react'
import EmptyState from '@/components/kokonutui/empty-state'
import {Button} from '@/preview/ui/button'
import {Input} from '@/preview/ui/input'
import {Select,SelectContent,SelectItem,SelectTrigger,SelectValue} from '@/preview/ui/select'
import type {TimedEvent} from '../calls/EventTimeline'
const RuntimeTrace=lazy(()=>import('./RuntimeTrace'))

type Pin={name:string;branch:string;commit:string;url?:string;workspace?:string;repository?:string}
type Props={pin:Pin;visit:(path:string,line:number)=>void}
export type RuntimeEvent=Omit<TimedEvent,'honey'|'coverage'>&{location?:{path:string;line:number}}
type RecordData=Record<string,unknown>
function record(obj:unknown):obj is RecordData{return !!obj&&typeof obj==='object'&&!Array.isArray(obj)}
const label=(value:unknown):value is string=>typeof value==='string'&&!!value.trim()&&value.length<=512&&!/[\p{Cc}\p{Cf}]/u.test(value)
function attributes(source:unknown){
  const out=new Map<string,string>()
  if(!Array.isArray(source))return out
  for(const pair of source){
    if(!record(pair)||typeof pair.key!=='string'||!record(pair.value))continue
    const value=pair.value.stringValue??pair.value.intValue
    if(out.has(pair.key))throw Error('DUPLICATE')
    if(label(value)||typeof value==='number'&&Number.isSafeInteger(value))out.set(pair.key,String(value))
  }
  return out
}
const urlKey=(url:string)=>url.replace(/\/$/,'').replace(/\.git$/,'')
function matches(pin:Pin,resource:Map<string,string>,span:Map<string,string>){
  const values=(...keys:string[])=>keys.flatMap(key=>[resource.get(key),span.get(key)]).filter((v):v is string=>v!==undefined)
  const revisions=values('vcs.ref.head.revision','vcs.revision','vcs.repository.ref.revision')
  if(!revisions.length||!revisions.every(rev=>rev.toLowerCase()===pin.commit.toLowerCase()))return false
  const urls=values('vcs.repository.url.full','vcs.repository.url')
  const names=values('vcs.repository.name')
  if(pin.url)return urls.length>0&&urls.every(value=>urlKey(value)===urlKey(pin.url!))
  return names.length>0&&names.every(value=>value===(pin.repository??pin.name))
}
function location(fields:Map<string,string>){
  const path=fields.get('code.file.path')??fields.get('code.filepath')
  const line=Number(fields.get('code.line.number')??fields.get('code.lineno'))
  if(!path||/[\\:]/.test(path)||path.split('/').some(p=>!p||p==='..'||p==='.')||!Number.isSafeInteger(line)||line<1)return
  return {path,line}
}
const ns=(value:unknown):value is string=>typeof value==='string'&&/^[1-9]\d{0,19}$/.test(value)&&BigInt(value)<=18446744073709551615n
// OTLP is a local, read-only view. It cannot supply a release ID or a honey ID.
export function readRuntime(input:unknown,pin:Pin){
  if(!record(input)||!Array.isArray(input.resourceSpans)||!/^([a-f0-9]{40}|[a-f0-9]{64})$/i.test(pin.commit))throw Error('FORMAT')
  const traces=new Map<string,RuntimeEvent[]>()
  const seen=new Set<string>()
  for(const resource of input.resourceSpans){
    if(!record(resource)||!record(resource.resource)||!Array.isArray(resource.scopeSpans))throw Error('FORMAT')
    const fields=attributes(resource.resource.attributes)
    for(const scope of resource.scopeSpans){
      if(!record(scope)||!Array.isArray(scope.spans))throw Error('FORMAT')
      for(const span of scope.spans){
        if(!record(span))throw Error('FORMAT')
        const attrs=attributes(span.attributes)
        if(!matches(pin,fields,attrs))continue
        const {traceId,spanId,name,startTimeUnixNano:start,endTimeUnixNano:end}=span
        if(!label(traceId)||!/^(?!0+$)[a-f0-9]{32}$/i.test(traceId)||!label(spanId)||!/^(?!0+$)[a-f0-9]{16}$/i.test(spanId)||
          !label(name)||!ns(start)||!ns(end)||BigInt(start)>BigInt(end))throw Error('FORMAT')
        const run=traceId.toLowerCase(),id=spanId.toLowerCase()
        if(seen.has(run+id))throw Error('DUPLICATE')
        seen.add(run+id)
        const get=(key:string)=>attrs.get(key)??fields.get(key)
        const events=traces.get(run)??[]
        events.push({run,id,name,start,end,clock:'Unix',instance:get('service.instance.id')??get('service.name'),
          process:get('process.pid')??get('process.executable.name')??'—',thread:get('thread.id')??get('thread.name')??'—',
          location:location(attrs)})
        traces.set(run,events)
      }
    }
  }
  for(const events of traces.values())events.sort((a,b)=>Number(BigInt(a.start)-BigInt(b.start)))
  return traces
}
export function AtlasRuntime({pin,visit}:Props){
  return <RuntimeView key={JSON.stringify([pin.workspace,pin.repository,pin.name,pin.url,pin.commit])} pin={pin} visit={visit}/>
}
function RuntimeView({pin,visit}:Props){
  const input=useRef<HTMLInputElement>(null)
  const [traces,setTraces]=useState(new Map<string,RuntimeEvent[]>())
  const [run,choose]=useState('')
  const [error,report]=useState('')
  const [busy,wait]=useState(false)
  const [revision,advance]=useState(0)
  const events=traces.get(run)
  async function load(file:File){
    if(busy)return
    wait(true);report('');setTraces(new Map());choose('')
    try{
      if(file.size>16*1024*1024)return report('请选择 16 MB 以内的 OTLP JSON 文件')
      const data=readRuntime(JSON.parse(await file.text()),pin)
      const first=data.keys().next().value
      if(!first)return report('未找到仓库和提交均匹配的运行记录')
      setTraces(data);choose(first);advance(n=>n+1)
    }catch(e){report(e instanceof Error&&e.message==='DUPLICATE'?'记录中有重复的事件或属性':'无法读取这份 OTLP JSON')}
    finally{wait(false)}
  }
  const action=<Button type="button" size="sm" variant="outline" disabled={busy} onClick={()=>input.current?.click()}>
    <FileUp/>{busy?'读取中…':'导入 OTLP JSON'}
  </Button>
  return <section aria-label="运行时序" className="atlas-runtime min-w-0">
    <Input hidden type="file" accept=".json,application/json" ref={input} style={{display:'none'}}
      onChange={e=>{const file=e.currentTarget.files?.[0];e.currentTarget.value='';if(file)void load(file)}}/>
    {events?<><div className="flex flex-wrap items-center gap-2">
      {traces.size>1&&<Select value={run} onValueChange={choose}>
        <SelectTrigger aria-label="调用追踪"><SelectValue/></SelectTrigger>
        <SelectContent>{[...traces.keys()].map(id=><SelectItem key={id} value={id}>{id}</SelectItem>)}</SelectContent>
      </Select>}
      <span className="grow">{events.length} 个事件</span>{action}
    </div>
    <Suspense fallback={<span role="status">读取中…</span>}>
      <RuntimeTrace key={run+revision} events={events} visit={visit}/>
    </Suspense></>:<div className="flex flex-col items-center gap-2 pb-5">
      {!busy&&<EmptyState title="暂无运行记录" className="min-h-0 border-0 bg-transparent dark:bg-transparent dark:text-inherit"/>}
      {error&&<p role="alert">{error}</p>}
      {action}
    </div>}
  </section>
}
