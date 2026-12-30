import type { Session } from './client'
import type { Release, Outputs } from '../../api/contracts'
import { symbolLocation } from '../../api/publication'
import { syntaxLabel } from '../ServiceReader'
import type { Source } from './changes'

export type Pin = Release & { slot: string | null; profile: string; ref: string }
type Evidence = { id: string; file: string; line: number; name: string; kind: string }
export type Edge = {
  from: string
  to: string
  site?: string
  honey?: string
  fragment?: string
  destination?: string
  detail?: string
  layer: string
  depth: number
}
export type Connections = {
  pin: Pin
  anchors: Evidence[]
  labels: Map<string, string>
  edges: Edge[]
  gaps: Set<string>
}

async function pages<T>(
  signal: AbortSignal,
  read: (cursor: { cursor?: string }) => Promise<{ next_cursor: string | null; items: T[] }>,
) {
  const seen = new Set<string>(),
    rows: T[] = []
  let next: string | null = null
  do {
    signal.throwIfAborted()
    const result: { next_cursor: string | null; items: T[] } = await read(next ? { cursor: next } : {})
    signal.throwIfAborted()
    for (const item of result.items) rows.push(item)
    next = result.next_cursor
    if (next !== null) {
      if (!next || seen.has(next)) throw Error('游标失效')
      seen.add(next)
    }
  } while (next !== null)
  return rows
}

export async function pins(session: Session, repo: string, refs: string[], signal: AbortSignal, verifiedShortName?: string) {
  const { workspace, management: m } = session
  if (!m) throw Error('未连接本地索引')
  const result = new Map<string, Pin>()
  const matches = (name?: string) => !!name && (name === repo || name === verifiedShortName)
  const add = (ref: string, release: string, profile: string, slot: string | null) => {
    if (refs.includes(ref))
      result.set(JSON.stringify([ref, release, slot]), { workspace, release, ref, slot, profile })
  }
  if (m.history) {
    const history = m.history
    try {
      await pages(signal, async (cursor) => {
        const data = await history.history({ workspace, ...cursor }, signal)
        if (data.workspace !== workspace) throw Error()
        for (const release of data.releases) {
          const meta = data.details.get(release)
          if (!meta || 'unavailable' in meta || meta.overlay) continue
          if (matches(meta.repository)) add(meta.commit, release, meta.profile, null)
          for (const dep of meta.dependencies) {
            const parts = dep.split(' · ')
            if (parts.length === 3 && matches(parts[1])) add(parts[2], release, meta.profile, parts[0])
          }
        }
        return { items: [], next_cursor: data.next_cursor }
      })
    } catch {
      signal.throwIfAborted()
    }
  }
  for (const repository of m.repositories.filter(matches)) {
    try {
      const status = await m.request({ action: 'status', workspace, repository }, signal)
      if (status.workspace !== workspace || status.repository !== repository) continue
      for (const row of status.branches) {
        if (!row.missing && row.published_commit && row.release)
          add(row.published_commit, row.release, row.profile, null)
      }
    } catch {
      signal.throwIfAborted()
    }
  }
  return [...result.values()]
}

type Site = Extract<Outputs['query']['result'], { op: 'source_symbols' }>['rows'][number]
const isDoc = (path: string) => /\.(md|markdown|mdx|rst|adoc|txt)$/i.test(path)

// Keep line coverage independent of the number of tokens on each changed line.
function lineFor(s: Source, start: number, end: number, covered: Set<number>) {
  let lo = 0,
    hi = s.edits.length
  while (lo < hi) {
    const mid = lo + Math.floor((hi - lo) / 2)
    if (s.edits[mid].after <= start) lo = mid + 1
    else hi = mid
  }
  if (lo === s.edits.length || s.edits[lo].first >= end) return
  for (let i = lo; i < s.edits.length && s.edits[i].first < end; i++) covered.add(s.edits[i].line)
  return s.edits[lo].line
}

export async function associate(
  session: Session,
  pin: Pin,
  sources: Map<string, Source>,
  signal: AbortSignal,
  progress: (s: string) => void,
): Promise<Connections> {
  const { workspace, release } = pin,
    scope = { workspace, release }
  const { service, management } = session
  const gaps = new Set<string>(),
    anchors: Evidence[] = [],
    labels = new Map<string, string>(),
    edges: Edge[] = []
  const report = { pin, gaps, anchors, labels, edges }
  const context = await service.call('context', scope, signal)
  function bound(row: Release) {
    if (row.workspace !== workspace || row.release !== release) throw Error('版本不匹配')
  }
  bound(context)
  const select = async (relation: string, args: (string | null)[]) =>
    pages<string[]>(signal, async (cursor) => {
      const response = await service.call(
        'query',
        { ...scope, request: { op: 'select', relation, args, limit: 100, ...cursor } },
        signal,
      )
      bound(response)
      const page = response.result
      if (
        page.op !== 'select' ||
        page.rows.some((row) => row.length !== args.length || args.some((v, i) => v !== null && v !== row[i]))
      )
        throw Error('关系不匹配')
      return { items: page.rows, next_cursor: page.next_cursor }
    })
  const symbol = management?.symbol
  if (!symbol) throw Error('未授权符号位置')
  const symbols = new Map<
    string,
    Promise<{ label: string; location: ReturnType<typeof symbolLocation> } | undefined>
  >()
  function lookup(id: string) {
    const saved = symbols.get(id)
    if (saved) return saved
    const work = (async () => {
      signal.throwIfAborted()
      try {
        const r = await symbol!({ ...scope, symbol: id }, signal)
        if (r.release !== release) throw Error()
        return { label: r.label, location: symbolLocation(r.location) }
      } catch {
        signal.throwIfAborted()
        gaps.add('部分符号缺少位置')
        return undefined
      }
    })()
    symbols.set(id, work)
    return work
  }
  const decode = new TextDecoder('utf-8', { fatal: true, ignoreBOM: true })
  const edgeKeys = new Set<string>()
  function connect(from: string, to: string, layer: string, depth = 0, site?: string, honey?: string) {
    const key = JSON.stringify([from, to, layer, site])
    if (!edgeKeys.has(key)) {
      edgeKeys.add(key)
      edges.push({ from, to, site, honey, layer, depth })
    }
  }
  const docLabels = new Map<string, string>()
  const touched = new Set<string>()
  const covered = new Map([...sources.keys()].map((path) => [path, new Set<number>()]))
  const docFiles = [...sources.keys()].filter(isDoc)
  const seenDocs = new Set<string>()
  const docPair = (snapshot: string, frag: string) => snapshot + '/' + frag
  const changedDocs = new Set<string>()
  progress('匹配变更位置')
  const coordinates = await select('R04', [null, null])
  const unrelated = new Set<string>()
  for (const [file, id] of coordinates) {
    if (unrelated.has(file) && !docFiles.length) continue
    signal.throwIfAborted()
    const row = await lookup(id)
    if (!row || row.location.file !== file) continue
    const { location } = row
    for (const b of location.bindings ?? []) {
      if (!context.targets.includes(b.target)) continue
      for (const doc of b.documents) {
        if (doc.state !== 1 || !context.snapshots.includes(doc.snapshot)) continue
        const bytes = sources.get(doc.name)
        if (!docLabels.has(doc.fragment)) docLabels.set(doc.fragment, doc.heading?.[1] || doc.name)
        if (!bytes || doc.revision !== pin.ref) continue
        const start = Number(doc.start),
          end = Number(doc.end)
        if (
          !Number.isSafeInteger(start) ||
          !Number.isSafeInteger(end) ||
          end > bytes.bytes.length ||
          end <= start
        )
          continue
        try {
          if (decode.decode(bytes.bytes.subarray(start, end)) !== doc.text) continue
        } catch {
          continue
        }
        const line = lineFor(bytes, start, end, covered.get(doc.name)!)
        if (!line) continue
        changedDocs.add(docPair(doc.snapshot, doc.fragment))
        if (!seenDocs.has(doc.fragment)) {
          seenDocs.add(doc.fragment)
          anchors.push({
            id: doc.fragment,
            file: doc.name,
            line,
            name: doc.heading?.[1] || doc.name,
            kind: '文档',
          })
        }
        docLabels.set(doc.fragment, doc.name + ' · L' + line)
      }
    }
    const key = syntaxLabel(row.label)
    if (!key) continue
    const source = sources.get(key.path)
    if (!source || key.slot !== pin.slot) {
      unrelated.add(file)
      continue
    }
    if (key.digest !== source.digest) {
      gaps.add(key.path + ' · 内容摘要不符')
      continue
    }
    const start = Number(key.start),
      end = start + key.length
    if (start !== Number(location.start) || end !== Number(location.end) || end > source.bytes.length) {
      gaps.add(key.path + ' · 锚点不一致')
      continue
    }
    const line = lineFor(source, start, end, covered.get(key.path)!)
    const name = new TextDecoder()
      .decode(source.bytes.subarray(start, Math.min(end, start + 256)))
      .split(/\r?\n/)[0]
      .trim()
    labels.set(id, name || key.label)
    if (!line) continue
    touched.add(id)
    anchors.push({
      id,
      file: key.path,
      line,
      name,
      kind: key.role === 'decl' ? '声明' : key.role === 'call' ? '调用' : '引用',
    })
  }
  for (const [path, source] of sources) {
    const n = source.edits.length - covered.get(path)!.size
    if (n) gaps.add(path + ' · ' + n + ' 行' + (isDoc(path) ? '未匹配已授权片段' : '未命中符号'))
  }
  if (!anchors.length) return report
  progress('追踪调用与文档')
  const optional = async <T>(task: () => Promise<T[]>, reason: string) => {
    try {
      return await task()
    } catch {
      signal.throwIfAborted()
      gaps.add(reason)
      return []
    }
  }
  const sites = await optional(
    () =>
      pages<Site>(signal, async (cursor) => {
        const r = await service.call(
          'query',
          { ...scope, request: { op: 'source_symbols', limit: 100, ...cursor } },
          signal,
        )
        bound(r)
        if (r.result.op !== 'source_symbols') throw Error()
        return { items: r.result.rows, next_cursor: r.result.next_cursor }
      }),
    '缺少语法调用索引',
  )
  const positions = new Set(coordinates.map(([, id]) => id))
  const documents: { from: string; to: string; kind: string; snapshot: string; detail?: string }[] = []
  for (const [relation, arity, title] of [
    ['R36', 2, '注释'],
    ['R56', 3, '文档引用'],
    ['R57', 3, '示例'],
    ['R60', 4, '约束'],
    ['R62', 6, '设计决策'],
  ] as const) {
    const rows = await optional(() => select(relation, Array(arity).fill(null)), relation + ' 未覆盖')
    for (const row of rows) {
      const snapshot = arity === 2 ? '' : row[0]
      if (snapshot && !context.snapshots.includes(snapshot)) continue
      const [from, to] = relation === 'R62' ? [row[5], row[1]] : arity === 2 ? row : row.slice(1)
      const detail =
        relation === 'R62'
          ? '决策 ' + row[2] + ' · 方案 ' + row[3] + ' · 理由 ' + row[4]
          : relation === 'R60'
            ? '条款 ' + row[3]
            : undefined
      documents.push({ from, to, kind: title, snapshot, detail })
      // R56 can point to a section heading, and a decision can concern
      // a non-source object. Neither is by itself a callable declaration.
      const changed = snapshot ? changedDocs.has(docPair(snapshot, from)) : seenDocs.has(from)
      if (changed && positions.has(to)) touched.add(to)
    }
  }
  const roots = new Set(touched)
  for (const s of sites) {
    if (touched.has(s.site) || touched.has(s.reference)) {
      if (s.owner) {
        roots.add(s.owner)
        connect(s.site, s.owner, '静态所属函数', 0)
      }
      if (s.target) {
        roots.add(s.target)
        connect(s.reference, s.target, '静态引用解析', 0, s.site)
      }
    }
  }
  const linked = new Set(roots)
  function expandSyntax(direction: 'incoming' | 'outgoing') {
    const index = new Map<string, Site[]>()
    for (const s of sites) {
      const id = direction === 'incoming' ? s.target : s.owner
      if (!id) continue
      if (!index.has(id)) index.set(id, [])
      index.get(id)!.push(s)
    }
    const distance = new Map([...roots].map((id) => [id, 0]))
    for (const [id, depth] of distance) {
      for (const s of index.get(id) ?? []) {
        if (!s.owner || !s.target) continue
        const next = direction === 'incoming' ? s.owner : s.target
        connect(s.owner, s.target, direction === 'incoming' ? '静态上游' : '静态下游', depth + 1, s.site)
        linked.add(next)
        linked.add(s.site)
        linked.add(s.reference)
        if (!distance.has(next)) distance.set(next, depth + 1)
      }
    }
  }
  expandSyntax('incoming')
  expandSyntax('outgoing')
  for (const target of context.targets) {
    const starters = new Set(roots)
    for (const [rule, name] of [
      ['R14', '所属函数'],
      ['R10', '引用解析'],
      ['R18', '调用目标'],
    ] as const) {
      for (const [, left, right] of await optional(
        () => select(rule, [target, null, null]),
        rule + ' 未覆盖',
      )) {
        const from = rule === 'R14' ? right : left,
          to = rule === 'R14' ? left : right
        if (touched.has(from)) {
          starters.add(to)
          linked.add(to)
          connect(from, to, name + ' · ' + target)
        }
      }
    }
    for (const direction of ['incoming', 'outgoing'] as const) {
      const distance = new Map([...starters].map((id) => [id, 0]))
      for (const [id, depth] of distance) {
        const direct = await optional(
          () =>
            pages<Outputs['calls']['items'][number]>(signal, async (cursor) => {
              const r = await service.call(
                'calls',
                { ...scope, target, symbol: id, scope: 'direct', direction, limit: 100, ...cursor },
                signal,
              )
              bound(r)
              if (r.coverage !== 'complete') gaps.add('调用覆盖不完整 · ' + target)
              return r
            }),
          '调用查询失败 · ' + target,
        )
        for (const edge of direct) {
          if ((direction === 'incoming' ? edge.callee : edge.caller) !== id) {
            gaps.add('调用端点不一致 · ' + target)
            continue
          }
          const next = direction === 'incoming' ? edge.caller : edge.callee
          if (edge.site) linked.add(edge.site)
          connect(
            edge.caller,
            edge.callee,
            (direction === 'incoming' ? '上游' : '下游') + ' · ' + target,
            depth + 1,
            edge.site,
            edge.honey_id,
          )
          linked.add(next)
          if (!distance.has(next)) distance.set(next, depth + 1)
        }
      }
    }
    for (const id of starters) {
      const refs = await optional(
        () =>
          pages<Outputs['references']['items'][number]>(signal, async (cursor) => {
            const r = await service.call(
              'references',
              { ...scope, target, declaration: id, limit: 100, ...cursor },
              signal,
            )
            bound(r)
            if (r.coverage !== 'complete') gaps.add('引用覆盖不完整 · ' + target)
            return r
          }),
        '引用查询失败 · ' + target,
      )
      for (const r of refs) {
        linked.add(r.reference)
        connect(r.reference, id, '引用 · ' + target, 0, undefined, r.honey_id)
      }
    }
  }
  for (const s of sites) {
    if (s.target) continue
    const outgoing = touched.has(s.site) || touched.has(s.reference) || !!(s.owner && linked.has(s.owner))
    // An unresolved call in another file may name a changed declaration as
    // a candidate. Show that possible caller without using it as a BFS root.
    const candidates = outgoing ? s.candidates : s.candidates.filter((id) => linked.has(id))
    if (!outgoing && !candidates.length) continue
    gaps.add('存在未解析调用')
    for (const candidate of candidates)
      connect(s.owner || s.reference, candidate, outgoing ? '候选下游' : '候选上游', 0, s.site)
    if (s.truncated) gaps.add('候选未列全')
  }
  const relevant = new Set(changedDocs)
  const addDocument = (
    from: string,
    to: string,
    layer: string,
    snapshot: string,
    destination?: string,
    note?: string,
  ) => {
    const detail = [snapshot && '快照 ' + snapshot, note].filter(Boolean).join(' · ')
    const key = JSON.stringify([from, to, layer, detail])
    if (edgeKeys.has(key)) return
    edgeKeys.add(key)
    edges.push({
      from,
      to,
      layer,
      fragment: docLabels.get(from) || '片段 ' + from,
      destination,
      detail,
      depth: 0,
    })
  }
  for (const { from, to, kind, snapshot, detail } of documents) {
    const changed = snapshot ? changedDocs.has(docPair(snapshot, from)) : seenDocs.has(from)
    const incomingSection = kind === '文档引用' && changedDocs.has(docPair(snapshot, to))
    if (!linked.has(to) && !changed && !incomingSection) continue
    if (snapshot) relevant.add(docPair(snapshot, from))
    const destination = positions.has(to) ? undefined : docLabels.get(to) || '对象 ' + to
    addDocument(from, to, kind, snapshot, destination, detail)
  }
  if (relevant.size) {
    const claims = await optional(() => select('R61', [null, null, null, null]), '主张未覆盖')
    const fragmentsByClaim = new Map<string, Set<string>>()
    for (const [snapshot, frag, label, claim] of claims) {
      if (!relevant.has(docPair(snapshot, frag))) continue
      addDocument(frag, claim, '已发布主张', snapshot, '主张 ' + claim, '标签 ' + label)
      const key = docPair(snapshot, claim)
      if (!fragmentsByClaim.has(key)) fragmentsByClaim.set(key, new Set())
      fragmentsByClaim.get(key)!.add(frag)
    }
    if (fragmentsByClaim.size) {
      const events = await optional(() => select('R59', [null, null, null]), '运行记录未覆盖')
      for (const [snapshot, claim, event] of events) {
        for (const frag of fragmentsByClaim.get(docPair(snapshot, claim)) ?? [])
          addDocument(frag, event, '运行记录', snapshot, '事件 ' + event, '主张 ' + claim)
      }
    }
  }
  if (!context.targets.length) gaps.add('缺少构建目标')
  return report
}
