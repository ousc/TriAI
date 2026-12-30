import { schemas, protocol, errors, type Inputs, type Outputs } from './generated'

export type { Inputs, Outputs }
export type Operation = keyof Inputs
export type Context = Outputs['context']
export type Release = Pick<Context, 'workspace' | 'release'>
export type Page = Outputs[Exclude<Operation, 'context' | 'query' | 'explain'>]
export type ErrorCode = typeof errors[number] | 'UNAVAILABLE'
export class ServiceError extends Error {
  constructor(readonly code: ErrorCode) { super(code) }
}
export interface Service {
  call<K extends Operation>(op: K, args: Inputs[K], signal?: AbortSignal): Promise<Outputs[K]>
}
// One transport per negotiated connection. The transport binds abort to cancel(request_id).
export type Frame = { [K in Operation]: { id: string, op: K, args: Inputs[K] } }[Operation]
export interface Transport {
  protocol: number
  send(frame: Frame, signal?: AbortSignal): Promise<unknown>
}

function record(x: unknown): x is Record<string, unknown> {
  return x !== null && typeof x === 'object' && !Array.isArray(x)
}
interface Shape {
  type?: string
  properties?: Record<string, Shape | undefined>
  required?: string[]
  $defs?: Record<string, Shape>
  $ref?: string
  anyOf?: Shape[]
  oneOf?: Shape[]
  enum?: unknown[]
  const?: unknown
  pattern?: string
  minLength?: number
  minItems?: number
  maxItems?: number
  items?: Shape
  prefixItems?: Shape[]
  minimum?: number
  maximum?: number
}

// Restricted to the closed schemas accepted by generate-desktop.cjs.
// Keep this interpreter CSP-safe in the desktop WebView.
function valid(shape: Shape, x: unknown, root = shape, depth = 0): boolean {
  if (depth > 256) return false
  const check = (s: Shape, value: unknown) => valid(s, value, root, depth + 1)
  if (shape.$ref) return check(root.$defs!.expression, x)
  if (shape.oneOf) return shape.oneOf.filter(s => check(s, x)).length === 1
  if (shape.anyOf) return shape.anyOf.some(s => check(s, x))
  if (shape.enum) return shape.enum.includes(x)
  if ('const' in shape) return shape.const === x
  switch (shape.type) {
    case 'object':
      return record(x) && shape.required!.every(k => Object.hasOwn(x, k))
        && Object.keys(x).every(k => Object.hasOwn(shape.properties!, k) && check(shape.properties![k]!, x[k]))
    case 'array':
      if (!Array.isArray(x) || x.length < (shape.minItems ?? 0) || x.length > (shape.maxItems ?? Infinity)) return false
      for (let i = 0; i < x.length; i++) {
        const item = shape.prefixItems?.[i] ?? shape.items
        if (!item || !check(item, x[i])) return false
      }
      return true
    case 'string': return typeof x === 'string' && x.length >= (shape.minLength ?? 0)
      && (!shape.pattern || new RegExp(shape.pattern).test(x))
    case 'number': return Number.isFinite(x)
    case 'integer': return typeof x === 'number' && Number.isSafeInteger(x)
      && x >= (shape.minimum ?? -Infinity) && x <= (shape.maximum ?? Infinity)
    case 'boolean': return typeof x === 'boolean'
    case 'null': return x === null
    default: return false
  }
}

type SourceRequest=Extract<Inputs['query']['request'],{op:'source_symbols'}>
type SourcePage=Extract<Outputs['query']['result'],{op:'source_symbols'}>

// Numeric IDs may be larger than the WebView's safe integer range.
export function orderedId(a:string,b:string){
  return a.length===b.length?a<b:a.length<b.length
}
type DocumentRequest=Extract<Inputs['query']['request'],{op:'document_relations'}>
type DocumentPage=Extract<Outputs['query']['result'],{op:'document_relations'}>
function checkIndexedPage(request:SourceRequest|DocumentRequest,page:SourcePage|DocumentPage){
  const {rows,next_cursor}=page
  if(rows.length>(request.limit??10)||(!rows.length&&(request.cursor!==undefined||next_cursor!==null))||
    (next_cursor!==null&&(!next_cursor.trim()||next_cursor===request.cursor)))
    throw new ServiceError('BAD_FRAME')
  for(let i=1;i<rows.length;i++){
    if(!orderedId(rows[i-1].site,rows[i].site))throw new ServiceError('BAD_FRAME')
  }
}
export function checkSourcePage(request:SourceRequest,page:SourcePage){
  checkIndexedPage(request,page)
  for(const row of page.rows){
    const {site,reference,owner,target,candidates,truncated}=row
    if(site===reference||
      (target!==null&&(owner===null||candidates.length!==0||truncated))||
      (truncated&&candidates.length!==32)||
      candidates.some((candidate,index)=>index>0&&!orderedId(candidates[index-1],candidate))||
      (request.entity!==undefined&&![site,reference,owner,target,...candidates].includes(request.entity)))
      throw new ServiceError('BAD_FRAME')
  }
}

export function createService(transport: Transport): Service {
  if (transport.protocol !== protocol) throw new ServiceError('BAD_PROTOCOL')
  let next = 0n
  return {
    async call<K extends Operation>(op: K, args: Inputs[K], signal?: AbortSignal): Promise<Outputs[K]> {
      if (signal?.aborted) throw new ServiceError('CANCELLED')
      if (!Object.hasOwn(schemas, op) || !valid(schemas[op].inputSchema, args)) throw new ServiceError('BAD_QUERY')
      const id = String(++next)
      const frame = { id, op, args: structuredClone(args) } as Frame
      let reply: unknown
      try { reply = await transport.send(frame, signal) }
      catch { throw new ServiceError(signal?.aborted ? 'CANCELLED' : 'UNAVAILABLE') }
      if (signal?.aborted) throw new ServiceError('CANCELLED')
      if (!record(reply) || reply.id !== id || Object.keys(reply).length !== 2) throw new ServiceError('BAD_FRAME')
      if (Object.hasOwn(reply, 'error') && errors.some(e => e === reply.error)) throw new ServiceError(reply.error as ErrorCode)
      const value = reply.result
      if (!Object.hasOwn(reply, 'result') || !record(value) || !valid(schemas[op].outputSchema, value)
        || (frame.args.workspace !== undefined && frame.args.workspace !== value.workspace)
        || (frame.args.release !== undefined && frame.args.release !== value.release)
        || (frame.op === 'query' && (!record(value.result) || value.result.op !== frame.args.request.op))
        || (frame.op === 'explain' && (!record(value.result) || value.result.view !== frame.args.view))) {
        throw new ServiceError('BAD_FRAME')
      }
      if(frame.op==='query'&&frame.args.request.op==='source_symbols'){
        const {result}=value as Outputs['query']
        if(result.op!=='source_symbols')throw new ServiceError('BAD_FRAME')
        checkSourcePage(frame.args.request,result)
      }
      if(frame.op==='query'&&frame.args.request.op==='document_relations'){
        const {result}=value as Outputs['query']
        if(result.op!=='document_relations')throw new ServiceError('BAD_FRAME')
        checkIndexedPage(frame.args.request,result)
      }
      return value as Outputs[K]
    }
  }
}
