import { ServiceError } from '../../api/contracts'
import { errors } from '../../api/generated'
import type { Binding, BindingHost, Configuration } from './BindingEditor'
import { validBranch, validId } from './sync'

type Save = Parameters<BindingHost['save']>[0]
export type BindingFrame = {id:string} & (
  {op:'binding_read';args:{workspace:string;repository:string}} |
  {op:'binding_save';args:Save & {repository:string}}
)

function exact(value:unknown,keys:string[]):boolean {
  return !!value && typeof value==='object' && !Array.isArray(value)
    && Object.keys(value).length===keys.length && keys.every(k=>Object.hasOwn(value,k))
}
const revision=(s:string)=>typeof s==='string' && /^[1-9][0-9]{0,19}$/.test(s) && BigInt(s)<=18446744073709551615n
function head(row:Omit<Binding,'slot'>) {
  return validId(row.repository) && validBranch(row.branch) && !/[\u061c\u200e\u200f\u202a-\u202e\u2066-\u2069]/u.test(row.branch)
    && typeof row.commit==='string' && /^(?:[0-9a-f]{40}|[0-9a-f]{64})$/.test(row.commit)
}
function same(a:Omit<Binding,'slot'>,b:Omit<Binding,'slot'>) {
  return a.repository===b.repository && a.branch===b.branch && a.commit===b.commit
}
type RefIndex=Map<string,Map<string,string>>
function validatedRefs(view:Configuration, repository:string):RefIndex|undefined {
  if (!exact(view,['revision','profile','profiles','mounts','refs']) || !revision(view.revision) ||
      !Array.isArray(view.profiles) || view.profiles.length>128 || !view.profiles.every(validId) ||
      !view.profiles.includes(view.profile) || new Set(view.profiles).size!==view.profiles.length ||
      !Array.isArray(view.mounts) || !view.mounts.length ||
      !Array.isArray(view.refs)) return
  const {mounts,refs}=view
  const slots=new Set<string>()
  const index:RefIndex=new Map()
  for (const m of mounts) {
    if (!exact(m,['slot','repository','branch','commit']) || !validId(m.slot) || !head(m) || slots.has(m.slot)) return
    slots.add(m.slot)
    if (!index.has(m.repository)) index.set(m.repository,new Map())
  }
  if (mounts[0].slot!=='root' || mounts[0].repository!==repository) return
  for (const r of refs) {
    if (!exact(r,['repository','branch','commit']) || !head(r)) return
    const branches=index.get(r.repository)
    if (!branches || branches.size>=512 || branches.has(r.branch)) return
    branches.set(r.branch,r.commit)
  }
  if (mounts.every(m=>index.get(m.repository)?.get(m.branch)===m.commit)) return index
}

export function createBindingHost(workspace:string,repository:string,connection:()=>AbortSignal,
  check:()=>void,close:()=>void,invoke:(frame:BindingFrame,signal:AbortSignal)=>Promise<unknown>):BindingHost {
  let next=0n
  let previous:{scope:AbortSignal;view:Configuration;refs:RefIndex}|undefined
  async function run(scope:{workspace:string},signal:AbortSignal,save?:Save) {
    check()
    if (scope.workspace!==workspace) throw new ServiceError('FORBIDDEN')
    if (signal.aborted) throw new ServiceError('CANCELLED')
    const socket=connection()
    if (socket.aborted) throw new ServiceError('UNAVAILABLE')
    if (save) {
      const last=previous?.view
      const refs=previous?.refs
      if (!last || !refs || previous?.scope!==socket || save.revision!==last.revision ||
          !last.profiles.includes(save.profile) || save.mounts.length!==last.mounts.length ||
          save.mounts.some((m,i)=>m.slot!==last.mounts[i].slot || m.repository!==last.mounts[i].repository ||
            refs.get(m.repository)?.get(m.branch)!==m.commit)) throw new ServiceError('STALE_PARENT')
    }
    const ticket=++next
    const id='binding-'+String(ticket)
    const frame:BindingFrame=save
      ? {id,op:'binding_save',args:{...structuredClone(save),repository}}
      : {id,op:'binding_read',args:{workspace,repository}}
    try {
      const reply=await invoke(structuredClone(frame),signal) as {id:string;result:Configuration;error?:string}
      check()
      if (signal.aborted || next!==ticket) throw new ServiceError('CANCELLED')
      if (socket.aborted || socket!==connection()) throw new ServiceError('UNAVAILABLE')
      if (reply?.id!==id) throw new ServiceError('BAD_FRAME')
      if (exact(reply,['id','error'])) throw new ServiceError(errors.find(e=>e===reply.error) ?? 'BAD_FRAME')
      const refs=exact(reply,['id','result']) ? validatedRefs(reply.result,repository) : undefined
      if (!refs) throw new ServiceError('BAD_FRAME')
      const view=reply.result
      if (frame.op==='binding_save') {
        const submitted=frame.args
        if (BigInt(view.revision)!==BigInt(submitted.revision)+1n || view.profile!==submitted.profile ||
            view.mounts.length!==submitted.mounts.length || view.mounts.some((m,i)=>
              m.slot!==submitted.mounts[i].slot || !same(m,submitted.mounts[i]))) throw new ServiceError('BAD_FRAME')
      }
      if (previous && BigInt(view.revision)<BigInt(previous.view.revision)) throw new ServiceError('STALE_PARENT')
      previous={scope:socket,view:structuredClone(view),refs}
      return view
    } catch (error) {
      const failure=error instanceof ServiceError ? error : new ServiceError('UNAVAILABLE')
      if (ticket===next && save && failure.code!=='BUSY') previous=undefined
      if (['BAD_FRAME','UNAUTHORIZED','FORBIDDEN'].includes(failure.code)) close()
      throw failure
    }
  }
  return {read:(args,signal)=>run(args,signal),save:(args,signal)=>run(args,signal,args)}
}
