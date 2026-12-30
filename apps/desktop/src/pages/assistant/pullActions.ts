import { navigate } from '../../navigation/routes'
import { api, errorLabel, type Changed, type Provider, type Session } from '../pulls/client'
import catalog from '../../../src-tauri/src/setup/pulls/catalog.json'

export type Pull = { repo: string; number: number; title: string; updated: string; draft: boolean }

type Row = Record<string, unknown>
export const object = (value: unknown): Row =>
  value && typeof value === 'object' && !Array.isArray(value) ? (value as Row) : {}
const str = (value: unknown) => (typeof value === 'string' ? value : '')
export const oid = (value: unknown) =>
  /^(?:[\da-f]{40}|[\da-f]{64})$/i.test(str(value)) ? str(value).toLowerCase() : ''
export const isDocument = (path: string) => /\.(md|markdown|mdx|rst|adoc|txt)$/i.test(path)
// GitCode also exposes namespace.path + path. Display names and the PR
// author's login need not identify the fork, particularly for organizations.
function repository(value: unknown) {
  const repo = object(value)
  const owner = str(object(repo.namespace).path)
  const path = str(repo.path)
  const full = str(repo.full_name) || (owner && path ? owner + '/' + path : '')
  if (full && (!/^[\w.-]+\/[\w.-]+$/.test(full) || full.split('/').some((s) => /^\.+$/.test(s))))
    throw 'FORMAT'
  return full
}
export function pull(value: unknown): Pull {
  const row = object(value)
  const repo =
    repository(object(row.base).repo) ||
    repository(row.target_project) ||
    str(row.repository_url).match(/\/repos\/([^/]+\/[^/]+)$/)?.[1] ||
    str(row.html_url).match(/^https:\/\/[^/]+\/([^/]+\/[^/]+)\/(?:pull|pulls|merge_requests)\//)?.[1]
  const number = Number(row.number)
  if (!repo || !/^[\w.-]+\/[\w.-]+$/.test(repo) || !Number.isSafeInteger(number) || number < 1) throw 'FORMAT'
  return {
    repo,
    number,
    title: str(row.title) || '#' + number,
    updated: str(row.updated_at),
    draft: row.draft === true,
  }
}
export function file(value: unknown): Changed {
  const row = object(value),
    detail = object(row.patch)
  const path = str(detail.new_path) || str(row.filename) || str(detail.old_path)
  if (!path || path.includes('\0')) throw 'FORMAT'
  const status = detail.new_file
    ? 'added'
    : detail.deleted_file
      ? 'removed'
      : detail.renamed_file
        ? 'renamed'
        : str(row.status) || 'modified'
  return {
    path,
    previous: str(row.previous_filename) || str(detail.old_path) || path,
    status,
    patch: detail.too_large === 1 || detail.too_large === true ? '' : str(row.patch) || str(detail.diff),
  }
}
export function pair(value: unknown, pr: Pull) {
  const row = object(value),
    source = object(row.head),
    dest = object(row.base)
  const head = oid(source.sha),
    target = oid(dest.sha)
  const repo = repository(dest.repo) || repository(row.target_project)
  // A deleted fork can be null. Preserve the PR and its diff without
  // accidentally authorizing the same branch name in the target repository.
  const headRepo = source.repo === null ? '' : repository(source.repo) || repository(row.source_project)
  if (
    !head ||
    !target ||
    Number(row.number) !== pr.number ||
    (repo && repo.toLowerCase() !== pr.repo.toLowerCase())
  )
    throw 'FORMAT'
  return {
    head,
    target,
    headRepo,
    targetRepo: repo || pr.repo,
    headRef: str(source.ref),
    targetRef: str(dest.ref),
    count: typeof row.changed_files === 'number' ? row.changed_files : undefined,
  }
}

export const pullActions: Record<string, string> = {
  'pull.list': '读取我的活跃提交请求',
  'pull.view': '读取提交请求详情',
  'pull.baseline': '核对共同祖先与两端提交',
  'pull.diff': '读取提交请求差异',
  'pull.catalog': '搜索 GitCode API 目录',
  'pull.open': '定位提交请求或 GitCode API',
}
type Target = { provider: Provider; pull?: Pull; key?: string }
let pending: { target: Target; signal: AbortSignal; expires: number } | undefined
export function takePullTarget() {
  const value = pending
  pending = undefined
  if (value && !value.signal.aborted && value.expires > Date.now()) return value.target
}
function bad(): never {
  throw Error('BAD_FRAME')
}
function exact(args: Row, ...allowed: string[]) {
  if (Object.keys(args).some((k) => !allowed.includes(k))) bad()
}
function integer(value: unknown, min: number, max: number) {
  if (typeof value !== 'number' || !Number.isSafeInteger(value) || value < min || value > max) bad()
  return value
}
function slice(args: Row, max: number) {
  const offset = integer(args.offset === undefined ? 0 : args.offset, 0, 1_000_000)
  const limit = integer(args.limit === undefined ? Math.min(max, 10) : args.limit, 1, max)
  return { offset, end: offset + limit }
}
function search(args: Row) {
  exact(args, 'query', 'group', 'method', 'offset', 'limit')
  const { offset, end } = slice(args, 20)
  for (const value of [args.query, args.group, args.method]) {
    if (value !== undefined && (typeof value !== 'string' || value.length > 120)) bad()
  }
  const words = str(args.query).trim().toLowerCase().split(/\s+/)
  const items = catalog
    .filter(
      (d) =>
        (!args.group || args.group === d.group) &&
        (!args.method || str(args.method).toUpperCase() === d.method) &&
        words.every((w) => [d.key, d.group, d.method, d.path, d.title].join(' ').toLowerCase().includes(w)),
    )
    .sort((a, b) => a.key.localeCompare(b.key, 'en'))
  return {
    total: items.length,
    next: end < items.length ? { offset: end } : null,
    items: items
      .slice(offset, end)
      .map(({ key, title, group, method, path }) => ({ key, title, group, method, path })),
  }
}
function identity(args: Row): Pull {
  const repo = str(args.repo)
  if (
    !/^[\w.-]{1,200}\/[\w.-]{1,200}$/.test(repo) ||
    repo.split('/').some((part) => part === '.' || part === '..')
  )
    bad()
  const number = integer(args.number, 1, Number.MAX_SAFE_INTEGER)
  return { repo, number, title: '#' + number, updated: '', draft: false }
}
// Treat provider content as untrusted text. Never forward the raw response, URLs,
// author records, discussion bodies, API parameters, or secret-bearing files.
const sensitive =
  /password|passwd|private.?key|api.?key|secret|token|authorization|bearer\s|cookie|:\/\/[^/\s]+@|gh[pousr]_|github_pat_|AKIA[A-Z0-9]+|sk-[\w-]+|[A-Za-z0-9+_=-]{32,}/i
function clean(text: string, max = 200) {
  return sensitive.test(text)
    ? '[已隐藏]'
    : text.replace(/[\u0000-\u001f\u007f\u202a-\u202e\u2066-\u2069]/gu, ' ').slice(0, max)
}
function changes(item: Changed, include: boolean) {
  const { path, previous, patch } = item
  const blocked =
    [path, previous].some((p) =>
      /(^|\/)(\.env\b|\.npmrc|\.netrc|id_rsa|id_ed25519)|\.(pem|key|p12|pfx|jks)$|secret|credential/i.test(p),
    ) || /-----BEGIN [^-]*PRIVATE KEY/.test(patch)
  let added = 0,
    removed = 0
  const hunks: string[] = []
  const excerpt: string[] = []
  let length = 0
  let clipped = false
  for (const line of patch.split('\n')) {
    const range = line.match(/^@@ -\d+(?:,\d+)? \+\d+(?:,\d+)? @@/)
    if (range) {
      if (hunks.length < 12) hunks.push(range[0].slice(0, 80))
      else clipped = true
    } else if (line.startsWith('+')) added++
    else if (line.startsWith('-')) removed++
    if (include && !blocked) {
      if (length + line.length > 1000 || line.length > 300) {
        clipped = true
        continue
      }
      const text = range?.[0] ?? clean(line, 300)
      excerpt.push(text)
      length += text.length + 1
    }
  }
  return {
    path: clean(path, 350),
    previous: previous !== path ? clean(previous, 350) : undefined,
    status: clean(item.status, 32),
    document: isDocument(path),
    diff: patch
      ? {
          added,
          removed,
          hunks,
          excerpt: include && !blocked ? excerpt.join('\n') : undefined,
          clipped,
          hidden: include && blocked,
        }
      : null,
  }
}
export async function runPull(action: string, args: Row, session: Session | undefined, signal: AbortSignal) {
  function check() {
    signal.throwIfAborted()
    if (session && (session.remote || session.grant.aborted || session.status() !== 'connected'))
      throw Error('FORBIDDEN')
  }
  check()
  if (!Object.hasOwn(pullActions, action) || !args || typeof args !== 'object' || Array.isArray(args)) bad()
  args = { ...args }
  if (action === 'pull.catalog') return search(args)
  const provider = args.provider
  if (provider !== 'github' && provider !== 'gitcode') bad()
  if (action === 'pull.open') {
    exact(args, 'provider', 'repo', 'number', 'key')
    const target: Target = { provider }
    if (args.key !== undefined) {
      if (
        provider !== 'gitcode' ||
        args.repo !== undefined ||
        args.number !== undefined ||
        typeof args.key !== 'string' ||
        !catalog.some((d) => d.key === args.key)
      )
        bad()
      target.key = args.key
    } else if (args.repo !== undefined || args.number !== undefined) target.pull = identity(args)
    pending = { target, signal, expires: Date.now() + 5000 }
    if (session) navigate({ page: 'pulls' })
    else window.dispatchEvent(new CustomEvent('triai:startup-page', { detail: 'pulls' }))
    window.dispatchEvent(new Event('triai:pull-target'))
    return { page: 'pulls', provider, key: target.key, repo: target.pull?.repo, number: target.pull?.number }
  }
  // The desktop approval gate authorizes one read; input can never select the
  // generic API operation, change the host, or set credentials.
  const request = async (op: 'list' | 'view' | 'files' | 'compare', params: Row) => {
    check()
    const response = await api<unknown>(provider, op, params)
    check()
    return response
  }
  try {
    if (action === 'pull.list') {
      exact(args, 'provider', 'page', 'offset', 'limit')
      const page = integer(args.page === undefined ? 1 : args.page, 1, provider === 'github' ? 34 : 10000)
      const { offset, end } = slice(args, 20)
      const data = await request('list', { page })
      const row = object(data),
        items = Array.isArray(data) ? data : row.items
      if (!Array.isArray(items)) throw 'FORMAT'
      const rows = items
        .map(pull)
        .sort(
          (a, b) => b.updated.localeCompare(a.updated) || a.repo.localeCompare(b.repo) || a.number - b.number,
        )
      const more =
        typeof row.total_count === 'number' ? page * 30 < Math.min(row.total_count, 1000) : items.length >= 30
      const next =
        end < rows.length
          ? { page, offset: end }
          : more && page < (provider === 'github' ? 34 : 10000)
            ? { page: page + 1, offset: 0 }
            : null
      return {
        provider,
        next,
        partial: row.incomplete_results === true || Number(row.total_count) > 1000,
        items: rows
          .slice(offset, end)
          .map((x) => ({ ...x, title: clean(x.title), updated: clean(x.updated, 40) })),
      }
    }
    const diff = action === 'pull.diff'
    exact(
      args,
      'provider',
      'repo',
      'number',
      ...(diff ? ['page', 'offset', 'limit', 'head', 'target', 'includePatch'] : []),
    )
    const pr = identity(args)
    const id = { repo: pr.repo, number: pr.number }
    const page = integer(args.page === undefined ? 1 : args.page, 1, provider === 'github' ? 30 : 1)
    const { offset, end } = slice(args, 10)
    if (args.includePatch !== undefined && typeof args.includePatch !== 'boolean') bad()
    if ((args.head !== undefined && !oid(args.head)) || (args.target !== undefined && !oid(args.target)))
      bad()
    if ((page > 1 || offset > 0) && (!args.head || !args.target)) bad()
    const row = object(await request('view', id))
    const start = pair(row, pr)
    const { head, target } = start
    if ((args.head && oid(args.head) !== head) || (args.target && oid(args.target) !== target)) throw 'STALE'
    const pins = {
      provider,
      ...id,
      ...start,
      headRef: clean(start.headRef),
      targetRef: clean(start.targetRef),
    }
    if (action === 'pull.view')
      return {
        ...pins,
        title: clean(str(row.title)),
        state: clean(str(row.state), 24),
        draft: row.draft === true,
        updated: clean(str(row.updated_at), 40),
      }
    let result
    if (diff) {
      const rows = await request('files', { ...id, page })
      if (!Array.isArray(rows)) throw 'FORMAT'
      const files = rows.map(file).sort((a, b) => a.path.localeCompare(b.path))
      if (new Set(files.map((f) => f.path)).size !== files.length) throw 'STALE'
      const seen = provider === 'github' ? (page - 1) * 100 + files.length : files.length
      const more =
        provider === 'github' &&
        files.length === 100 &&
        page < 30 &&
        (start.count === undefined || seen < start.count)
      const next =
        end < files.length
          ? { page, offset: end, head, target }
          : more
            ? { page: page + 1, offset: 0, head, target }
            : null
      result = {
        ...pins,
        next,
        partial: !more && (start.count !== undefined ? seen !== start.count : seen >= 3000),
        items: files.slice(offset, end).map((f) => changes(f, args.includePatch === true)),
      }
    } else {
      let base = ''
      try {
        const comparison = object(await request('compare', { ...id, base: target, head }))
        base = oid(object(comparison.merge_base_commit).sha)
      } catch (error) {
        if (error !== 'ABSENT') throw error
      }
      result = { ...pins, base: base || null }
    }
    const latest = pair(await request('view', id), pr)
    if (
      head !== latest.head ||
      target !== latest.target ||
      start.count !== latest.count ||
      start.headRepo !== latest.headRepo ||
      start.targetRepo !== latest.targetRepo ||
      start.headRef !== latest.headRef ||
      start.targetRef !== latest.targetRef
    )
      throw 'STALE'
    return result
  } catch (error) {
    check()
    if (error instanceof Error) throw error
    return { error: errorLabel(error) }
  }
}
