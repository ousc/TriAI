import {saveAgentLink} from './selectionTools'
import {getProvider} from './provider-state'
import type { Session } from '../pulls/client'
import { checkStatus } from '../repositories/sync'
import { entry } from '../documents/library'
import { anchor, extract, links, verify, type Span } from '../documents/linkStore'

// The dispatcher obtains consent for each action, including reads. No caller
// can supply a workspace, native path, remote URL, Git expression or content.
export const sourceActions: Record<string, string> = {
  'source.list': '查看提交文件列表',
  'source.read': '读取源码片段',
  'source.links': '查看引用与关联',
  'source.link': '添加引用或关联',
  'source.unlink': '撤销引用或关联',
}
function invalid(): never {
  throw Error('BAD_FRAME')
}
function record(value: unknown, keys: string[]) {
  if (
    !value ||
    typeof value !== 'object' ||
    Array.isArray(value) ||
    Object.keys(value).some((key) => !keys.includes(key))
  )
    return invalid()
  return { ...value } as Record<string, unknown>
}
function number(value: unknown, min = 1, max = Number.MAX_SAFE_INTEGER) {
  if (typeof value !== 'number' || !Number.isSafeInteger(value) || value < min || value > max)
    return invalid()
  return value
}
function path(value: unknown, prefix = false) {
  if (typeof value !== 'string' || !value || /[\\\p{Cc}\p{Cf}]/u.test(value) || /^[A-Za-z]:/.test(value))
    return invalid()
  const key = prefix ? value.replace(/\/$/, '') : value
  if (key.split('/').some((s) => !s || s === '.' || s === '..')) return invalid()
  return value
}
function range(args: Record<string, unknown>, bounded = true) {
  const start = number(args.start),
    end = number(args.end, start)
  if (bounded && end - start >= 200) return invalid()
  return { path: path(args.path), start, end }
}
function sha(value: unknown) {
  if (typeof value !== 'string' || !/^[0-9a-f]{64}$/.test(value)) return invalid()
  return value
}
function span(value: unknown, bounded = true): Span {
  const args = record(value, ['path', 'start', 'end', 'digest', 'excerptDigest'])
  return { ...range(args, bounded), digest: sha(args.digest), excerptDigest: sha(args.excerptDigest) }
}
function page<T>(rows: T[], offset: number, limit: number) {
  const items: T[] = []
  let budget = 10000
  for (const row of rows.slice(offset, offset + limit)) {
    budget -= JSON.stringify(row).length + 1
    if (budget < 0) {
      if (!items.length) throw Error('LIMIT')
      break
    }
    items.push(row)
  }
  const next = offset + items.length
  return { items, total: rows.length, next_offset: next < rows.length ? next : null }
}

export async function runSource(
  action: string,
  args: Record<string, unknown>,
  session: Session | undefined,
  signal: AbortSignal,
) {
  signal.throwIfAborted()
  if (!Object.hasOwn(sourceActions, action)) return invalid()
  const fields =
    action === 'source.link'
      ? ['kind', 'from', 'to']
      : action === 'source.unlink'
        ? ['id']
        : action === 'source.read'
          ? ['path', 'start', 'end']
          : ['path', 'offset', 'limit']
  const input = record(args, ['repository', 'commit', ...fields])
  const { repository, commit } = input
  if (
    typeof repository !== 'string' ||
    typeof commit !== 'string' ||
    !/^[0-9a-f]{40}(?:[0-9a-f]{24})?$/.test(commit)
  )
    return invalid()
  const host = session?.management
  if (
    !session ||
    session.remote ||
    !host ||
    host.workspace !== session.workspace ||
    !host.repositories.includes(repository)
  )
    throw Error('FORBIDDEN')
  const { workspace } = session
  const epoch = session.epoch()
  const scope = JSON.stringify([workspace, repository, commit])
  const pin = { workspace, repository, commit }
  const controller = new AbortController()
  const revoke = () => controller.abort()
  const grants = [signal, session.grant, host.grant]
  for (const grant of grants) {
    grant.addEventListener('abort', revoke, { once: true })
    if (grant.aborted) revoke()
  }
  const stop = session.subscribe(revoke)
  const active = controller.signal
  const check = () => {
    active.throwIfAborted()
    if (
      session.status() !== 'connected' ||
      session.epoch() !== epoch ||
      session.management !== host ||
      !host.repositories.includes(repository)
    )
      throw Error('FORBIDDEN')
  }
  async function browse(file: string | null) {
    check()
    const bridge = (
      window as Window & { __TAURI_INTERNALS__?: { invoke: (op: string, args: object) => Promise<unknown> } }
    ).__TAURI_INTERNALS__
    if (!bridge) throw Error('UNAVAILABLE')
    const raw = await bridge.invoke('triai_browse_source', { ...pin, name: repository, path: file })
    check()
    const row = record(raw, [
      'workspace',
      'repository',
      'commit',
      ...(file === null ? ['files'] : ['path', 'body', 'symbols']),
    ])
    if (row.workspace !== workspace || row.repository !== repository || row.commit !== commit)
      throw Error('STALE')
    return row
  }
  async function files() {
    const { files } = await browse(null)
    if (!Array.isArray(files) || !files.every((v) => typeof v === 'string')) return invalid()
    return files as string[]
  }
  async function load(file: string) {
    // Reopen a missing managed tree only at the same authorized commit.
    let row: Record<string, unknown>
    try {
      row = await browse(file)
    } catch (e) {
      if (e !== 'STALE') throw e
      if (!(await files()).includes(file)) throw Error('FORBIDDEN')
      row = await browse(file)
    }
    if (row.path !== file || typeof row.body !== 'string') return invalid()
    const result = await entry(file, row.body)
    check()
    return result
  }
  try {
    check()
    const status = checkStatus(
      { workspace, repository },
      await host.request({ workspace, repository, action: 'status' }, active),
    )
    check()
    if (
      !status.branches.some(
        (b) =>
          b.published_commit === commit ||
          ('commit' in b.selection ? b.selection.commit : b.remote_commit) === commit,
      )
    )
      throw Error('STALE')
    if (action === 'source.read') {
      const at = range(input)
      const file = await load(at.path)
      const text = extract(file, at.start, at.end)
      if (JSON.stringify(text).length > 10000) return { error: '片段过长，请缩小行号范围' }
      if (!text.trim()) return { ...pin, text, span: null }
      const selected = await anchor(file, at.start, at.end)
      check()
      return { ...pin, text, span: selected }
    }
    if (action === 'source.link') {
      const { kind } = input
      if (kind !== '引用' && kind !== '关联') return invalid()
      const from = span(input.from),
        to = span(input.to)
      if (JSON.stringify(from) === JSON.stringify(to)) return invalid()
      await verify(load, from)
      await verify(load, to)
      check()
      const result=await saveAgentLink(scope,kind,from,to,getProvider(),active)
      check()
      return { ...pin,...result }
    }
    if (action === 'source.unlink') {
      const { id } = input
      if (typeof id !== 'string' || !id) return invalid()
      const existing = await links(scope, undefined, active)
      check()
      if (!existing.some((row) => row.id === id)) throw Error('STALE')
      await links(scope, id, active)
      check()
      return { ...pin, id, removed: true }
    }
    const offset = input.offset === undefined ? 0 : number(input.offset, 0)
    const limit = input.limit === undefined ? 50 : number(input.limit, 1, 100)
    const filter = input.path === undefined ? '' : path(input.path, action === 'source.list')
    if (action === 'source.list') {
      const paths = await files()
      check()
      return { ...pin, ...page(filter ? paths.filter((p) => p.startsWith(filter)) : paths, offset, limit) }
    }
    const records = await links(scope, undefined, active)
    check()
    const rows = records.flatMap((r) => {
      if (filter && r.from.path !== filter && r.to.path !== filter) return []
      try {
        const from = span(r.from, false),
          to = span(r.to, false)
        const expected=r.origin==='agent'?['agent',r.kind,from,to,r.selections?.[0]??null]:[r.kind,from,to]
        if (r.id !== JSON.stringify(expected)) return []
        return [{ id: r.id, origin: r.origin, kind: r.kind, from, to, provider:r.provider,created:r.created }]
      } catch {
        return []
      }
    })
    return { ...pin, ...page(rows, offset, limit) }
  } finally {
    stop()
    for (const grant of grants) grant.removeEventListener('abort', revoke)
  }
}
