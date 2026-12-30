// One packaged engine per viewer process. Reuse grammar registrations across
// navigation, including when the host cannot create a module worker.
type Callback = (html?: string) => void
let worker: Worker | undefined
let fallback: Promise<typeof import('./engine/markit.mjs')> | undefined
let serial = 0
const pending = new Map<number, {body:string; callbacks:Set<Callback>}>()
// Source highlighting and Markdown share the same worker. Returning to a
// rendered chapter must not queue it behind an in-flight large source file.
// Cache only MarkIt output, never citations, permissions or navigation state.
const rendered = new Map<string,string>()
const maxChars = 4 * 1024 * 1024 // up to 8 MiB of UTF-16 payload
let chars = 0
function remember(body:string,html:string){
  const size=body.length+html.length
  if(size>maxChars||rendered.has(body))return
  while(chars+size>maxChars||rendered.size>=12){
    const oldest=rendered.entries().next().value
    if(!oldest)break
    rendered.delete(oldest[0])
    chars-=oldest[0].length+oldest[1].length
  }
  rendered.set(body,html)
  chars+=size
}

function finish(id: number, html?: string) {
  const job = pending.get(id)
  pending.delete(id)
  if(!job)return
  if(html!==undefined)remember(job.body,html)
  for(const receive of job.callbacks)receive(html)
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

// Fetch the engine while the repository tree opens. No file data is requested.
export function warmRenderer() {
  if (worker || fallback || typeof Worker === 'undefined') return
  try {
    worker = new Worker(new URL('./render.worker.ts', import.meta.url), {type:'module'})
    worker.onmessage = ({data}) => {
      if (data.error) void inWebView(data.id)
      else finish(data.id, data.html)
    }
    worker.onerror = recover
    worker.onmessageerror = recover
  } catch { recover() }
}

export function renderDocument(body: string, receive: Callback) {
  const hit=rendered.get(body)
  if(hit!==undefined){
    rendered.delete(body)
    rendered.set(body,hit)
    receive(hit)
    return
  }
  const forward:Callback=html=>receive(html)
  for(const [id,job] of pending){
    if(job.body!==body)continue
    job.callbacks.add(forward)
    return ()=>unsubscribe(id,forward)
  }
  const id = ++serial
  pending.set(id, {body,callbacks:new Set([forward])})
  if (fallback) void inWebView(id)
  else {
    try {
      warmRenderer()
      if (!worker) throw Error('WORKER_UNAVAILABLE')
      worker.postMessage({id,body})
    } catch { recover() }
  }
  return () => unsubscribe(id,forward)
}

function unsubscribe(id:number,callback:Callback){
  const job=pending.get(id)
  if(!job)return
  job.callbacks.delete(callback)
  // StrictMode can reattach the same document within the current task.
  if(!job.callbacks.size)queueMicrotask(()=>{
    if(!job.callbacks.size)pending.delete(id)
  })
}
