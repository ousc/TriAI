import {ServiceError,type Release} from './contracts'

export type CallBinding=Release & {
  relation:string;member:boolean;rule_version:string;honey_id:string;args:readonly string[]
}
type Args=Release & {repository:string;honey_id:string;args:string[]}
export type SourceFrame={id:string;op:'call_source';args:Args}
export type Fragment={offset:string;text:string}
export type CallSource={
  workspace:string;repository:string;grant:AbortSignal
  read:(binding:CallBinding,signal:AbortSignal)=>Promise<Fragment>
}

const natural=(value:unknown)=>typeof value==='string'&&/^(0|[1-9][0-9]*)$/.test(value)
const bound=(value:unknown)=>typeof value==='string'&&!!value.trim()&&!/\p{Cc}/u.test(value)
export function available(binding:CallBinding,workspace:string){
  return binding.workspace===workspace&&bound(binding.release)&&bound(binding.honey_id)&&
    binding.rule_version==='triai/1'&&binding.member===true&&binding.relation==='R18'&&
    Array.isArray(binding.args)&&binding.args.length===3&&Array.from(binding.args).every(natural)
}
function record(value:unknown):value is Record<string,unknown>{
  return !!value&&typeof value==='object'&&!Array.isArray(value)
}
const limit=64*1024
const invalid=():never=>{throw new ServiceError('BAD_FRAME')}

// The authorized service verifies the archive and relation. This boundary
// independently matches its response to the requested record before decoding.
export function sourceReply(expected:SourceFrame,reply:unknown):Fragment {
  if(!record(reply)||Reflect.ownKeys(reply).length!==2)return invalid()
  const id=Object.getOwnPropertyDescriptor(reply,'id')
  if(!id?.enumerable||!Object.hasOwn(id,'value')||id.value!==expected.id)return invalid()
  const failure=Object.getOwnPropertyDescriptor(reply,'error')
  if(failure){
    if(!failure.enumerable||!Object.hasOwn(failure,'value'))return invalid()
    const code:unknown=failure.value
    if(code==='BAD_SOURCE'||code==='BUSY'||code==='NO_RELEASE')throw new ServiceError(code)
    if(code==='UNAUTHORIZED'||code==='FORBIDDEN')throw new ServiceError('FORBIDDEN')
    return invalid()
  }
  const result=Object.getOwnPropertyDescriptor(reply,'result')
  if(!result?.enumerable||!Object.hasOwn(result,'value'))return invalid()
  const data:unknown=result.value
  const keys=['workspace','repository','release','honey_id','args','offset','chunk']
  if(!record(data)||Object.keys(data).length!==keys.length||!keys.every(k=>Object.hasOwn(data,k))||
      data.workspace!==expected.args.workspace||data.repository!==expected.args.repository||
      data.release!==expected.args.release||data.honey_id!==expected.args.honey_id||
      !Array.isArray(data.args)||data.args.length!==3||!Array.from(data.args).every((v,i)=>v===expected.args.args[i]))return invalid()
  const {offset,chunk}=data
  if(typeof offset!=='string'||offset.length>20||!natural(offset)||
      typeof chunk!=='string'||!chunk.length||chunk.length>Math.ceil(limit/3)*4)return invalid()
  try {
    const raw=atob(chunk)
    if(!raw.length||raw.length>limit||btoa(raw)!==chunk||
        BigInt(offset)+BigInt(raw.length)>18446744073709551615n)return invalid()
    const bytes=Uint8Array.from(raw,char=>char.charCodeAt(0))
    const text=new TextDecoder('utf-8',{fatal:true,ignoreBOM:true}).decode(bytes)
    return {offset,text}
  }catch{return invalid()}
}
