import {installGrammars} from './engine/assets'
import init, { render } from './engine/markit.mjs'
const ready = init()
self.onmessage = async ({data: {id, body}}: MessageEvent<{id:number; body:string}>) => {
  try {
    await ready
    installGrammars()
    self.postMessage({ id, html: render(body) })
  } catch {
    self.postMessage({ id, error: true })
  }
}
