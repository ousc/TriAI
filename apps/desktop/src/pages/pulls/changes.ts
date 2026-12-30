import { api, type Provider, type Changed } from './client'

// Unified patches use one-based line numbers. Source ranges are half-open UTF-8
// byte intervals over the original blob (including BOM, CRLF and final LF).
export type Side = 'base' | 'head'
export type Edit = { first: number; after: number; line: number }
export type Source = { digest: string; bytes: Uint8Array; edits: Edit[] }
export function changedLines(patch: string, side: Side, bytes: Uint8Array): Edit[] {
  const starts = [0]
  for (let i = 0; i < bytes.length; i++) if (bytes[i] === 10) starts.push(i + 1)
  const decode = new TextDecoder('utf-8', { fatal: true, ignoreBOM: true })
  const edits: Edit[] = []
  let old = 0,
    next = 0,
    oldCount = 0,
    nextCount = 0,
    active = false
  const check = () => {
    if (oldCount || nextCount) throw Error('差异不完整')
  }
  for (const row of patch.split('\n')) {
    const match = /^@@ -(\d+)(?:,(\d+))? \+(\d+)(?:,(\d+))? @@/.exec(row)
    if (match) {
      check()
      old = Number(match[1])
      oldCount = Number(match[2] ?? 1)
      next = Number(match[3])
      nextCount = Number(match[4] ?? 1)
      if (
        ![old, oldCount, next, nextCount].every(Number.isSafeInteger) ||
        (oldCount && !old) ||
        (nextCount && !next)
      )
        throw Error('差异范围无效')
      active = true
      continue
    }
    if (!active || !row || row.startsWith('\\')) continue
    if (!' +-'.includes(row[0])) throw Error('差异格式不支持')
    const line = side === 'base' ? old : next
    if (row[0] !== '+') {
      old++
      oldCount--
    }
    if (row[0] !== '-') {
      next++
      nextCount--
    }
    if (oldCount < 0 || nextCount < 0) throw Error('差异超出范围')
    if (row[0] === (side === 'base' ? '+' : '-')) continue
    const first = starts[line - 1],
      after = starts[line] ?? bytes.length
    if (first == null || first >= bytes.length) throw Error('行号与版本不符')
    const raw = decode.decode(bytes.subarray(first, after)).replace(/\r?\n$/, '')
    if (raw !== row.slice(1).replace(/\r$/, '')) throw Error('差异与原文不符')
    if (row[0] !== ' ') {
      if (edits.length && edits[edits.length - 1].line >= line) throw Error('差异区间重叠')
      edits.push({ first, after, line })
    }
  }
  check()
  if (!active) throw Error('缺少文本差异')
  return edits
}
export async function fetchChanges(
  files: Changed[],
  repo: string,
  provider: Provider,
  ref: string,
  side: Side,
  gaps: Set<string>,
  signal: AbortSignal,
) {
  const sources = new Map<string, Source>()
  for (const f of files) {
    signal.throwIfAborted()
    const path = side === 'base' ? f.previous || f.path : f.path
    if (
      side === 'base'
        ? ['new', 'added', 'created'].includes(f.status)
        : ['removed', 'deleted'].includes(f.status)
    )
      continue
    // A provider may omit a patch for a large addition or deletion. Only in
    // these two cases does the status independently establish every line.
    const whole =
      side === 'head'
        ? ['added', 'new', 'created'].includes(f.status)
        : ['removed', 'deleted'].includes(f.status)
    if (!whole && !f.patch) {
      gaps.add(path + ' · 缺少文本差异')
      continue
    }
    const sign = side === 'base' ? '-' : '+'
    if (!whole && !f.patch.split('\n').some((row) => row.startsWith(sign))) continue
    try {
      const raw = await api<{ content: string }>(provider, 'contents', { repo, ref, path })
      signal.throwIfAborted()
      if (typeof raw.content !== 'string') throw Error('缺少原文')
      const bytes = Uint8Array.from(atob(raw.content), (c) => c.charCodeAt(0))
      const digest = Array.from(new Uint8Array(await crypto.subtle.digest('SHA-256', bytes)), (n) =>
        n.toString(16).padStart(2, '0'),
      ).join('')
      const edits: Edit[] = []
      if (whole) {
        new TextDecoder('utf-8', { fatal: true }).decode(bytes)
        if (bytes.includes(0)) throw Error('二进制文件')
        for (let first = 0; first < bytes.length;) {
          const lf = bytes.indexOf(10, first),
            after = lf < 0 ? bytes.length : lf + 1
          edits.push({ first, after, line: edits.length + 1 })
          first = after
        }
      }
      const checked = whole ? edits : changedLines(f.patch, side, bytes)
      if (checked.length) sources.set(path, { digest, bytes, edits: checked })
    } catch {
      signal.throwIfAborted()
      gaps.add(path + ' · 原文或差异未核对')
    }
  }
  return sources
}
