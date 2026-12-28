import type {Inputs,Outputs} from './generated'

type Row=Outputs['trace']['items'][number]
type Event={id:string;instance:string;attempt:string;process:string;thread:string;clock:string;start:string;end:string}
export type ParentGroup={group:string;closed:boolean;inputs:number;missing:number}
type Timing={run:string;deployment:string;generation:string;send:Event;write:Event;parents:Map<string,ParentGroup[]>}
type Scope={snapshot:string;scope:string;key:string;state:'0'|'1'|'2'}
export type Capture={run:string;deployment:string;generation:string;windows:Scope[]}
export type TraceRow=Row|Capture
const summaries=new WeakMap<object,Capture>()
export function tracePage(page:Outputs['trace']){
  const summary=summaries.get(page)
  return {...page,items:summary?[summary,...page.items]:page.items}
}

// Never reuse clock metadata by ID across pages, grants or releases. The
// public schema still validates the exact original result after extraction.
const attached=new WeakMap<Row,Timing>()
export function traceTiming(row:Row){return attached.get(row)}

const record=(v:unknown):v is Record<string,unknown>=>!!v&&typeof v==='object'&&!Array.isArray(v)
const decimal=(v:unknown):v is string=>typeof v==='string'&&/^(0|[1-9][0-9]{0,127})$/.test(v)
const label=(v:unknown):v is string=>typeof v==='string'&&v.length>0&&v.length<=128&&
  v.trim()===v&&!/[\p{Cc}\p{Cf}\p{Cs}\p{Zl}\p{Zp}]/u.test(v)
function event(v:unknown):v is Event{
  return record(v)&&Object.keys(v).length===8&&decimal(v.id)&&decimal(v.instance)&&decimal(v.attempt)&&
    label(v.process)&&label(v.thread)&&label(v.clock)&&decimal(v.start)&&decimal(v.end)&&BigInt(v.start)<=BigInt(v.end)
}

export function decodeTrace(args:Inputs['trace'],reply:object){
  if(!record(reply)||!Object.hasOwn(reply,'timeline'))return reply
  const {timeline:t,result:r}=reply
  // Keep malformed attachments in the envelope so createService rejects it.
  if(Object.keys(reply).length!==3||!record(t)||Object.keys(t).length!==7||
      !record(r)||r.workspace!==args.workspace||r.release!==args.release||
      !Array.isArray(r.items)||r.items.length>256||!decimal(t.run)||t.run!==args.run||
      !label(t.generation)||!label(t.deployment)||!Array.isArray(t.parents)||t.parents.length>256||
      !Array.isArray(t.windows)||t.windows.length>64||!Array.isArray(t.links)||t.links.length>r.items.length||
      (!t.links.length&&(t.send!==null||!t.windows.length)))return reply
  const windows:Scope[]=[]
  const seen=new Set<string>()
  for(const window of t.windows){
    if(!Array.isArray(window)||window.length!==4)return reply
    const [snapshot,scope,key,state]=window
    const id=JSON.stringify([snapshot,scope,key])
    if(!decimal(snapshot)||!decimal(scope)||!decimal(key)||!['0','1','2'].includes(state)||seen.has(id))return reply
    seen.add(id)
    windows.push({snapshot,scope,key,state})
  }
  const rows=new Map<string,Row>()
  for(const row of r.items){
    if(!record(row)||typeof row.honey_id!=='string'||!/^[0-9a-f]{64}$/.test(row.honey_id)||
      rows.has(row.honey_id))return reply
    rows.set(row.honey_id,row as Row)
  }
  const entries=new Map<Row,Timing>()
  const endpoints=new Set<string>()
  const parents=new Map<string,ParentGroup[]>()
  for(const link of t.links){
    if(!event(t.send)||t.send.id!==args.send||!Array.isArray(link)||link.length!==2||
        typeof link[0]!=='string'||!event(link[1]))return reply
    const row=rows.get(link[0])
    if(!row||entries.has(row)||link[1].id!==row.write||row.write===args.send)return reply
    endpoints.add(t.send.id).add(link[1].id)
    entries.set(row,{run:t.run,generation:t.generation,deployment:t.deployment,send:t.send,write:link[1],parents})
  }
  let remaining=2048
  for(const parent of t.parents){
    if(!Array.isArray(parent)||parent.length!==5)return reply
    const [id,group,closed,inputs,missing]=parent
    if(!decimal(id)||!endpoints.has(id)||!decimal(group)||typeof closed!=='boolean'||
        !Number.isSafeInteger(inputs)||inputs<0||inputs>remaining||
        !Number.isSafeInteger(missing)||missing<0||missing>inputs)return reply
    remaining-=inputs
    const list=parents.get(id)??[]
    if(list.some(row=>row.group===group))return reply
    list.push({group,closed,inputs,missing})
    parents.set(id,list)
  }
  if(windows.length)summaries.set(r,{run:t.run,generation:t.generation,deployment:t.deployment,windows})
  for(const [row,timing] of entries)attached.set(row,timing)
  return {id:reply.id,result:r}
}
