// Run against the shipped files or a fresh out/ directory before copying them.
import assert from 'node:assert/strict'
import {readFileSync} from 'node:fs'
import {resolve} from 'node:path'
import {pathToFileURL} from 'node:url'

const shipped = new URL('../../src/pages/documents/engine/', import.meta.url)
const dir = process.argv[2] ? pathToFileURL(resolve(process.argv[2]) + '/') : shipped
const {default: init, installAsset, render, dispose} = await import(new URL('markit.mjs', dir))
await init(readFileSync(new URL('markit.wasm', dir)))
try {
  for (const [ids, scope, grammar] of JSON.parse(readFileSync(new URL('codehl.json', shipped)))) {
    installAsset(ids, scope, JSON.stringify(grammar))
  }
  const fence = (lang, body) => ['```' + lang, body, '```'].join('\n')
  const diagrams = [
    'flowchart TD\n    StartNode --> EndNode',
    'sequenceDiagram\n    Client->>Server: Request\n    Server-->>Client: Reply',
  ]
  const html = render([
    'Inline $x^2$',
    '$$\n\\frac{1}{2}\n$$',
    ...diagrams.map(source => fence('mermaid', source)),
    fence('cpp', 'int main() {\n    return 0;\n}'),
  ].join('\n\n'))
  assert.equal(html.match(/data-mermaid4cj="native"/g)?.length, 2)
  assert.equal(html.match(/<svg\b/g)?.length, 2)
  for (const label of ['StartNode', 'EndNode', 'Request', 'Reply']) assert.ok(html.includes(label), label)
  assert.match(html, /<msup>/)
  assert.match(html, /<mfrac>/)
  assert.match(html, /codehl-lang-cpp/)
  assert.match(html, /style="color:[^"]+">return<\/span>/)
  const untrusted = render(fence('mermaid','flowchart TD\n  A --> B\n  click A "javascript:alert(1)"'))
  assert.doesNotMatch(untrusted, /<script\b|(?:href|src)\s*=\s*["']javascript:/i)
  assert.match(render(fence('mermaid', diagrams[0])), /<svg\b/)
  console.log('Markit offline rendering passed (Mermaid, MathML, codehl, unsafe link, reuse)')
} finally { dispose() }
