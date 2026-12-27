import { ServiceError, type Release } from './contracts'
import { errors } from './generated'

type DirectoryScope = Release & {repository:string; path:string}
export type DirectoryFrame = {
  id:string
  op:'list_directory'
  args:DirectoryScope & {cursor:string|null}
}
export type DirectoryPage = DirectoryScope & {
  commit:string
  entries:{name:string;directory:boolean}[]
  next:string|null
}
export type DirectoryHost = {
  workspace:string
  repository:string
  grant:AbortSignal
  list:(release:string,path:string,cursor:string|null,signal:AbortSignal)=>Promise<DirectoryPage>
}

type Listing={release:string;socket:AbortSignal;pending:Map<string,string>;cursors:Map<string,string>}

// The native port authorizes each release. A return to a previous release
// keeps its immutable commit, but never resumes an abandoned listing.
export function directorySession(grant:AbortSignal){
  const commits=new Map<string,string>()
  let active:Listing|undefined
  grant.addEventListener('abort',()=>{active=undefined;commits.clear()},{once:true})
  return function begin(frame:DirectoryFrame,socket:AbortSignal){
    const {release,path,cursor}=frame.args
    if(grant.aborted)throw new ServiceError('FORBIDDEN')
    if(!active||active.release!==release||active.socket!==socket||(path===''&&cursor===null)){
      if(cursor!==null)throw new ServiceError('BAD_CURSOR')
      active={release,socket,pending:new Map(),cursors:new Map()}
    }
    const listing=active
    if(cursor!==null&&listing.cursors.get(path)!==cursor)throw new ServiceError('BAD_CURSOR')
    // Native cursors are single-use. Starting over also retires the old page.
    listing.cursors.delete(path)
    listing.pending.set(path,frame.id)
    function check(){
      if(active!==listing||listing.pending.get(path)!==frame.id)throw new ServiceError('CANCELLED')
    }
    return {
      check,
      accept(page:DirectoryPage){
        check()
        const pinned=commits.get(release)
        if(pinned!==undefined&&pinned!==page.commit)throw new ServiceError('BAD_FRAME')
        if(page.next!==null){
          if([...listing.cursors.values()].includes(page.next))throw new ServiceError('BAD_FRAME')
          listing.cursors.set(path,page.next)
        }
        commits.set(release,page.commit)
      },
      done(){
        if(listing.pending.get(path)===frame.id)listing.pending.delete(path)
      },
    }
  }
}

const encoder=new TextEncoder()
// Never decode, trim or normalize a Git tree name. Reject lone surrogates
// before TextEncoder can replace them with an unrelated valid name.
function name(value:unknown):value is string {
  return typeof value==='string' && value.length>0 && value.length<=255 &&
    value!=='.' && value!=='..' && !/[\\/:\p{Cc}\p{Cs}]/u.test(value) &&
    encoder.encode(value).length<=255
}
function validPath(path:unknown){
  return path==='' || (typeof path==='string' && path.length<=4096 &&
    encoder.encode(path).length<=4096 && path.split('/').every(name))
}
function validCursor(value:unknown):value is string|null{
  return value===null || (typeof value==='string' && /^[a-f0-9]{64}$/.test(value))
}
function exact(value:unknown,keys:string[]):value is Record<string,unknown>{
  return !!value && typeof value==='object' && !Array.isArray(value) &&
    Object.keys(value).length===keys.length && keys.every(key=>Object.hasOwn(value,key))
}
const bad=():never=>{throw new ServiceError('BAD_FRAME')}

export function directoryFrame(id:string,args:DirectoryFrame['args']):DirectoryFrame{
  if(typeof id!=='string' || !/^directory-[1-9][0-9]{0,117}$/.test(id) ||
    !exact(args,['workspace','repository','release','path','cursor']) ||
    ![args.workspace,args.repository,args.release].every(v=>typeof v==='string'&&v.trim()&&!/[\p{Cc}\p{Cs}]/u.test(v)) ||
    !validPath(args.path))throw new ServiceError('BAD_QUERY')
  if(!validCursor(args.cursor))throw new ServiceError('BAD_CURSOR')
  return {id,op:'list_directory',args}
}

export function directoryReply(frame:DirectoryFrame,reply:unknown):DirectoryPage{
  if(exact(reply,['id','error']) && reply.id===frame.id){
    const code=errors.find(candidate=>candidate===reply.error)
    throw new ServiceError(code??'BAD_FRAME')
  }
  if(!exact(reply,['id','result']) || reply.id!==frame.id)return bad()
  const page=reply.result
  const {workspace,repository,release,path,cursor}=frame.args
  if(!exact(page,['workspace','repository','release','path','commit','entries','next']) ||
    page.workspace!==workspace || page.repository!==repository || page.release!==release || page.path!==path ||
    typeof page.commit!=='string' || !/^(?:[0-9a-f]{40}|[0-9a-f]{64})$/.test(page.commit) ||
    !validCursor(page.next) || (page.next!==null && page.next===cursor) ||
    !Array.isArray(page.entries) || page.entries.length>64 || (!page.entries.length&&page.next!==null))return bad()
  const entries:DirectoryPage['entries']=[]
  const seen=new Set<string>()
  for(const entry of page.entries){
    if(!exact(entry,['name','directory']) || !name(entry.name) || typeof entry.directory!=='boolean' ||
      seen.has(entry.name))return bad()
    seen.add(entry.name)
    entries.push({name:entry.name,directory:entry.directory})
  }
  return {workspace,repository,release,path,entries,commit:page.commit,next:page.next}
}
