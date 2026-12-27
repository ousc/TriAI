import { errors } from './generated'
import { localOutputs, type LocalInput, type LocalOutput } from './local.generated'
import { ServiceError } from './contracts'

export type LocalOperation = keyof LocalInput
export type LocalFrame<K extends LocalOperation> = { id: string, op: K, args: LocalInput[K] }

function object(x: unknown): x is Record<string, unknown> {
  return typeof x === 'object' && x !== null && !Array.isArray(x)
}

function valid(kind: string, value: unknown): boolean {
  switch (kind) {
    case 'strings': return Array.isArray(value) && value.every(x => typeof x === 'string')
    case 'boolean': return typeof value === 'boolean'
    case 'nullable': return value === null || typeof value === 'string'
    case 'string': return typeof value === 'string'
    default: return false
  }
}

// The server performs the authorization check. Staged handles never grant access.
export function localReply<K extends LocalOperation>(frame: LocalFrame<K>, reply: unknown): LocalOutput[K] {
  if (!object(reply) || !frame.id.trim() || reply.id !== frame.id || Object.keys(reply).length !== 2
    || !Object.hasOwn(localOutputs,frame.op)) throw new ServiceError('BAD_FRAME')
  if (Object.hasOwn(reply,'error')) {
    const code = errors.find(x => x === reply.error)
    throw new ServiceError(code ?? 'BAD_FRAME')
  }
  const shape = localOutputs[frame.op]
  const result = reply.result
  if (!object(result) || Object.keys(result).length !== Object.keys(shape).length
    || !Object.entries(shape).every(([k,t]) => Object.hasOwn(result,k) && valid(t,result[k]))
    || ('sequence' in result && !/^(0|[1-9][0-9]*)$/.test(String(result.sequence)))
    || (Object.hasOwn(shape,'release') && 'release' in frame.args && frame.args.release !== result.release)
    || (Object.hasOwn(shape,'other_release') && 'other_release' in frame.args && frame.args.other_release !== result.other_release)) {
    throw new ServiceError('BAD_FRAME')
  }
  return result as LocalOutput[K]
}
