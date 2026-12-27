// Imported solely by the explicit sample host. Never starts a timer or fetches.
import {createSyncHost,type SyncStatus,type TrackedBranch} from './sync'

export function sampleSynchronization() {
  const states=new Map<string,SyncStatus>()
  const branch:TrackedBranch={tracking:'main',selection:{branch:'main'},profile:'debug',dependencies:'lock-1',
    generation:'1',remote_commit:'b'.repeat(40),published_commit:'a'.repeat(40),release:'38ac91f',
    missing:false,last_success:'1700000000',failure:null}
  return createSyncHost('fixture',async ({id,args})=>{
    const prior=states.get(args.repository)??{
      workspace:'fixture',repository:args.repository,revision:'1',enabled:true,paused:false,interval_seconds:900,
      running:false,manual_pending:false,last_success:branch.last_success,next_sync:null,failure:null,default_tracking:'main',
      branches:[branch,{...branch,tracking:'stable',selection:{branch:'release'},published_commit:'c'.repeat(40),
        release:'c41b02e',failure:'MISSING',missing:true,remote_commit:null}],
    } satisfies SyncStatus
    if(args.action==='status') return {id,result:prior}
    if(args.revision!==prior.revision) return {id,error:'STALE_PARENT'}
    const revision=String(BigInt(prior.revision)+1n)
    const result:SyncStatus={...prior,revision}
    switch(args.action){
      case 'configure':
        result.enabled=args.enabled
        result.paused=args.paused
        result.interval_seconds=args.interval_seconds
        break
      case 'sync':result.manual_pending=true;break
      case 'cancel':result.manual_pending=false;result.running=false;result.failure='CANCELLED';break
      case 'set_default':result.default_tracking=args.tracking;break
      case 'untrack':
        result.branches=prior.branches.filter(b=>b.tracking!==args.tracking)
        if(result.default_tracking===args.tracking) result.default_tracking=null
        break
      case 'track':
      case 'rebind':{
        const {tracking,selection,profile,dependencies}=args
        const existing=prior.branches.find(b=>b.tracking===tracking&&JSON.stringify(b.selection)===JSON.stringify(selection))
        result.branches=[...prior.branches.filter(b=>b.tracking!==tracking),{
          tracking,selection,profile,dependencies,generation:revision,remote_commit:null,missing:false,
          published_commit:existing?.published_commit??null,release:existing?.release??null,
          last_success:existing?.last_success??null,failure:null,
        }]
      }
    }
    states.set(args.repository,result)
    return {id,result}
  })
}
