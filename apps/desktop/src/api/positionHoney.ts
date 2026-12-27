import {ServiceError,type Release,type Service} from './contracts'

const natural=(value:unknown):value is string=>typeof value==='string'&&/^(0|[1-9][0-9]*)$/.test(value)

export async function positionHoney(service:Service,{workspace,release}:Release,entity:string,signal:AbortSignal):
  Promise<{file:string;entity:string;honey_id:string}>{
  if(signal.aborted)throw new ServiceError('CANCELLED')
  if(!natural(entity))throw new ServiceError('BAD_QUERY')
  // A second row or a continuation leaves the file ambiguous. Never choose
  // a file by rank or infer an ownership fact from the search label.
  const selection=await service.call('query',{workspace,release,
    request:{op:'select',relation:'R04',args:[null,entity],limit:2}},signal)
  if(signal.aborted)throw new ServiceError('CANCELLED')
  const result=selection?.result
  if(selection?.workspace!==workspace||selection.release!==release||result?.op!=='select'||
      result.next_cursor!==null||!Array.isArray(result.rows)||result.rows.length>1)
    throw new ServiceError('BAD_FRAME')
  if(!result.rows.length)throw new ServiceError('BAD_SOURCE')
  const row=result.rows[0]
  if(!Array.isArray(row)||row.length!==2||!natural(row[0])||row[1]!==entity)
    throw new ServiceError('BAD_FRAME')
  const file=row[0]
  const reply=await service.call('explain',{workspace,release,
    subject:{relation:'R04',args:[file,entity]},view:'summary'},signal)
  if(signal.aborted)throw new ServiceError('CANCELLED')
  const summary=reply?.result
  if(reply?.workspace!==workspace||reply.release!==release||reply.rule_version!=='triai/1'||
      summary?.view!=='summary'||summary.member!==true||summary.relation!=='R04'||
      !Array.isArray(summary.args)||summary.args.length!==2||summary.args[0]!==file||summary.args[1]!==entity||
      typeof summary.honey_id!=='string'||!/^[a-f0-9]{64}$/.test(summary.honey_id))
    throw new ServiceError('BAD_FRAME')
  return {file,entity,honey_id:summary.honey_id}
}
