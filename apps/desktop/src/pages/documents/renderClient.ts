// One packaged engine per viewer process. Reuse grammar registrations across
// navigation, including when the host cannot create a module worker.
type Callback = (html?: string) => void
let worker: Worker | undefined
let fallback: Promise<typeof import('./engine/markit.mjs')> | undefined
let serial = 0
const pending = new Map<number, {body: string; receive: Callback}>()

function finish(id: number, html?: string) {
  const job = pending.get(id)
  pending.delete(id)
  job?.receive(html)
}

async function inWebView(id: number) {
  let html: string | undefined
  try {
    const engine = await (fallback ??= (async () => {
      const module = await import('./engine/markit.mjs')
      await module.default()
      const {installGrammars} = await import('./engine/assets')
      installGrammars()
      return module
    })())
    const job = pending.get(id)
    if (job) html = engine.render(job.body)
  } catch { fallback = undefined }
  finish(id, html)
}

function recover() {
  worker?.terminate()
  worker = undefined
  for (const id of pending.keys()) void inWebView(id)
}

export function renderDocument(body: string, receive: Callback) {
  const id = ++serial
  pending.set(id, {body, receive})
  if (fallback) void inWebView(id)
  else {
    try {
      if (!worker) {
        worker = new Worker(new URL('./render.worker.ts', import.meta.url), {type:'module'})
        worker.onmessage = ({data}) => {
          if (data.error) void inWebView(data.id)
          else finish(data.id, data.html)
        }
        worker.onerror = recover
        worker.onmessageerror = recover
      }
      worker.postMessage({id,body})
    } catch { recover() }
  }
  return () => { pending.delete(id) }
}
