// Run in an isolated build checkout. Rebuild in memory and match dist before
// attributing JS modules. This is not an inventory of CSS, fonts or native code.
import { createHash } from 'node:crypto'
import fs from 'node:fs'
import path from 'node:path'
import { createRequire } from 'node:module'
import { fileURLToPath, pathToFileURL } from 'node:url'
import notices from './frontend_notices.cjs'

const root = fileURLToPath(new URL('../../../', import.meta.url))
const app = path.join(root, 'apps/desktop')
const dist = path.join(app, 'dist')
const store = path.join(root, 'node_modules/.pnpm')
const digest = data => createHash('sha256').update(data).digest('hex')
const lock = fs.readFileSync(path.join(root, 'pnpm-lock.yaml'))
const installed = notices.snapshots(fs.readFileSync(path.join(store, 'lock.yaml')))
const dirs = fs.readdirSync(store)
const owners = new Map()
for (const row of notices.snapshots(lock).values()) {
  const dir = notices.findPackage(store, dirs, row)
  if (!dir) continue
  if (installed.get(row.key)?.integrity !== row.integrity || owners.has(dir))
    throw Error('ambiguous installed package')
  owners.set(dir, row.key)
}

process.chdir(app)
const require = createRequire(path.join(app, 'package.json'))
const { build } = await import(pathToFileURL(require.resolve('vite')))
const result = await build({ root: app, mode: 'production', logLevel: 'error',
  build: { write: false } })
const outputs = new Map()
for (const file of result.output) {
  const name = file.fileName
  if (outputs.has(name)) throw Error('duplicate output')
  const bytes = file.type === 'chunk' ? file.code : file.source
  const entry = { sha256: digest(bytes), type: file.type }
  if (file.type === 'chunk') {
    const packages = new Set()
    let virtual = 0
    for (const [id, info] of Object.entries(file.modules)) {
      if (!info.renderedLength) continue
      const source = id.split('?')[0]
      if (!path.isAbsolute(source)) { virtual++; continue }
      let dir = path.dirname(path.normalize(source))
      while (!owners.has(dir) && path.basename(dir) !== 'node_modules'
             && path.dirname(dir) !== dir) dir = path.dirname(dir)
      if (owners.has(dir)) packages.add(owners.get(dir))
      else if (path.basename(dir) === 'node_modules') throw Error('unmapped dependency')
      else if (![app, path.join(root, 'integrations'), path.join(root, 'assets')].some(base =>
        path.normalize(source).startsWith(base + path.sep))) throw Error('unknown source')
    }
    entry.packages = [...packages].sort()
    entry.virtual_modules = virtual
  }
  outputs.set(name, entry)
}
function verify(dir) {
  if (fs.realpathSync.native(dir) !== dir) throw Error('redirected distribution')
  for (const item of fs.readdirSync(dir, { withFileTypes: true })) {
    const file = path.join(dir, item.name)
    if (item.isDirectory()) { verify(file); continue }
    const name = path.relative(dist, file).split(path.sep).join('/')
    if (!item.isFile() || outputs.get(name)?.sha256 !== digest(fs.readFileSync(file)))
      throw Error('distribution differs from production build: ' + name)
    seen.add(name)
  }
}
const seen = new Set()
verify(dist)
if (seen.size !== outputs.size || !seen.has('index.html') ||
    ![...outputs.values()].some(e => e.packages?.length)) throw Error('incomplete distribution')
console.log(JSON.stringify({ scope: 'rendered-js-modules', lock_sha256: digest(lock),
  outputs: Object.fromEntries([...outputs].sort(([a],[b]) => a.localeCompare(b))) }, null, 2))
