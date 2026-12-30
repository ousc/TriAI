import { entry, type FileEntry } from './library'

export type Span = { path: string; start: number; end: number; digest: string; excerptDigest: string }
export type ManualLink = {
  id: string
  scope: string
  origin: 'manual' | 'agent'
  provider?: 'builtin' | 'codex' | 'claude'
  kind: '引用' | '关联'
  from: Span
  to: Span
  created: number
  selections?: { from: number; to: number }[]
}
export type Load = (path: string) => Promise<FileEntry>
export const isMarkdown = (path: string) => /\.(md|markdown)$/i.test(path)
export const position = (s: Span) => s.path + ' · L' + s.start + (s.end === s.start ? '' : '–' + s.end)
export function extract(file: FileEntry, start: number, end: number) {
  const lines = file.md.split('\n')
  if (
    !Number.isSafeInteger(start) ||
    !Number.isSafeInteger(end) ||
    start < 1 ||
    end < start ||
    end > lines.length
  )
    throw Error('范围无效')
  return lines.slice(start - 1, end).join('\n')
}
export async function anchor(file: FileEntry, start: number, end: number): Promise<Span> {
  const excerpt = extract(file, start, end)
  if (!excerpt.trim()) throw Error('空片段')
  return {
    path: file.name,
    digest: file.digest,
    start,
    end,
    excerptDigest: (await entry(file.name, excerpt)).digest,
  }
}
export async function verify(load: Load, span: Span) {
  const file = await load(span.path)
  if (
    file.name !== span.path ||
    file.digest !== span.digest ||
    (await anchor(file, span.start, span.end)).excerptDigest !== span.excerptDigest
  )
    throw Error('片段已变化')
}
// A separate local store, with no write path to Git, the document library or published facts.
export function links(
  scope: string,
  change?: ManualLink | string,
  signal?: AbortSignal,
): Promise<ManualLink[]> {
  return new Promise((resolve, reject) => {
    const request = indexedDB.open('triai-source-links/1'+(document.documentElement.dataset.account??''), 1)
    request.onupgradeneeded = () =>
      request.result.createObjectStore('links', { keyPath: ['scope', 'id'] }).createIndex('scope', 'scope')
    request.onerror = () => reject(request.error)
    request.onblocked = () => reject(Error('存储不可用'))
    request.onsuccess = () => {
      const db = request.result
      if (signal?.aborted) {
        db.close()
        reject(Error('已取消'))
        return
      }
      const tx = db.transaction('links', change ? 'readwrite' : 'readonly')
      const abort = () => {
        try {
          tx.abort()
        } catch {
          /* Transaction already committed. */
        }
      }
      signal?.addEventListener('abort', abort, { once: true })
      const close = () => {
        signal?.removeEventListener('abort', abort)
        db.close()
      }
      tx.onabort = () => {
        close()
        reject(tx.error)
      }
      const store = tx.objectStore('links')
      if (typeof change === 'string') store.delete([scope, change])
      else if (change?.origin==='agent') store.add(change)
      else if (change) store.put(change)
      const query = store.index('scope').getAll(scope)
      tx.oncomplete = () => {
        close()
        if (change) window.dispatchEvent(new CustomEvent('triai:source-links',{detail:scope}))
        resolve(
          (query.result as ManualLink[]).filter(
            (row) =>
              row.scope === scope &&
              (row.origin === 'manual' || row.origin === 'agent') &&
              (row.kind === '引用' || row.kind === '关联') &&
              row.from &&
              row.to,
          ),
        )
      }
    }
  })
}
