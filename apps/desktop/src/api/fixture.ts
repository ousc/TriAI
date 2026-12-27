// Explicit sample/test imports only. Each instance owns its transport and data.
import { versions, forVersion } from '../sample'
import { createService, type ErrorCode, type Frame, type Service } from './contracts'
import { protocol } from './generated'

type Options = {
  delay?: number
  empty?: boolean
  error?: Exclude<ErrorCode,'UNAVAILABLE'>
  respond?: (frame: Frame) => unknown
}
export function createFixture(options: Options = {}): Service & { setHead(release: string): void } {
  let head: string = versions[0].commit
  const service = createService({
    protocol,
    async send(frame, signal) {
      const {id, op, args} = frame
      const release = args.release ?? head
      if (options.delay) await new Promise<void>(resolve => {
        function finish() {
          signal?.removeEventListener('abort', finish)
          clearTimeout(timeout)
          resolve()
        }
        const timeout = setTimeout(finish, options.delay)
        signal?.addEventListener('abort', finish, {once: true})
      })
      if (signal?.aborted) return {id, error:'CANCELLED'}
      if (options.error) return {id, error:options.error}
      if (options.respond) return {id, result: options.respond(frame)}
      const scope = {workspace: 'fixture', release}
      if (args.workspace !== undefined && args.workspace !== scope.workspace) return {id, error:'FORBIDDEN'}
      const version = versions.find(v => v.commit === release)
      if (!version) return {id, error:'NO_RELEASE'}
      if (op === 'context') return {id, result: {...scope, rule_version:'triai/1', targets:['1'], snapshots:['2'], changes:[]}}
      if (op === 'search') {
        if (args.mode === 'vector' || args.mode === 'hybrid') return {id,error:'INDEX_NOT_READY'}
        const hits = options.empty ? [] : forVersion(version)
          .map((row, i) => ({entity:String(i + 256), label:row.name, kind:row.kind, score:1, source:args.mode}))
          .filter(hit => args.mode === 'exact' ? hit.label === args.text : hit.label.includes(args.text))
        const key = JSON.stringify([release, args.mode, args.text, args.limit])
        const start = args.cursor === undefined ? 0 : hits.findIndex((_, i) => args.cursor === key + i)
        if (start < 0) return {id,error:'BAD_CURSOR'}
        const end = start + (args.limit ?? 100)
        const next_cursor = end < hits.length ? key + end : null
        return {id, result:{...scope, coverage:'complete', items:hits.slice(start,end), next_cursor}}
      }
      // Unmodelled projections have unknown coverage, never a fabricated negative proof.
      if (op === 'query' || op === 'explain') return {id,error:'INDEX_NOT_READY'}
      return {id, result:{...scope, coverage:'unknown', items:[], next_cursor:null}}
    }
  })
  return {...service, setHead(release) {
    if (!versions.some(v => v.commit === release)) throw new RangeError('Unknown fixture release')
    head = release
  }}
}
