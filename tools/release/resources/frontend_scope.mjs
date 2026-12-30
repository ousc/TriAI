// Run in an isolated build checkout. Keep rendered code, loaded styles and
// emitted assets distinct. A build-time input is not proof of redistribution.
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
const loaded = new Set()
const result = await build({ root: app, mode: 'production', logLevel: 'error',
  plugins: [{name: 'triai-observe-module-inputs', buildEnd() {
    for (const id of this.getModuleIds()) loaded.add(id)
  }}],
  build: { write: false } })
const relative = (base, file) => path.relative(base, file).split(path.sep).join('/')
const compare = (a, b) => a < b ? -1 : a > b ? 1 : 0
const sorted = map => Object.fromEntries([...map].sort(([a],[b]) => compare(a,b)))
const plan = path.join(root, 'tools/rules/plan.json')
const project = source => source === plan ||
  /^lean\/model\/[A-H]\.rules$/.test(relative(root, source)) ||
  source === path.join(app,'src-tauri/artwork/64.png') ||
  source === path.join(app,'src-tauri/src/setup/pulls/catalog.json') || [path.join(app,'src'),path.join(root,'integrations'),
  path.join(root,'assets')].some(base => source.startsWith(base + path.sep)) ||
  source === path.join(app,'index.html')
function owner(source) {
  // A bundled submodule is owned by the enclosing pinned tarball. The
  // npm archive inspector separately enumerates its nested declarations.
  let dir = path.dirname(source)
  while (!owners.has(dir) && path.dirname(dir) !== dir)
    dir = path.dirname(dir)
  if (owners.has(dir)) return {key:owners.get(dir), base:dir}
  if (!project(source) || relative(root,source).split('/').includes('node_modules')) throw Error('unknown module source')
  return {key:null, base:root}
}
const assets = new Map()
function input(source) {
  const {key,base} = owner(source)
  const name = relative(base,source)
  const ref = (key || 'workspace') + '/' + name
  if (!assets.has(ref)) {
    const stat = fs.lstatSync(source)
    if (!stat.isFile() || fs.realpathSync.native(source) !== source || stat.size > 64*1024*1024)
      throw Error('unsafe asset input')
    assets.set(ref,{package:key, path:name, sha256:digest(fs.readFileSync(source))})
  }
  return ref
}
// Tailwind can consume CSS in its own importer outside the bundler module
// graph. Identify the concrete package and theme files selected by this app.
input(path.join(app, 'index.html'))
const styles = path.join(app,'src/kokonut.css')
for (const [,specifier] of fs.readFileSync(styles,'utf8').matchAll(/@import\s+["'](tailwindcss\/[^"']+\.css)["']/g)) {
  input(require.resolve(specifier))
}
for (const id of loaded) {
  const source = id.split('?')[0]
  if (path.isAbsolute(source) && /\.(?:css|svg|woff2?|ttf|otf|png|webp|jpe?g|wasm|html)$/i.test(source))
    input(path.normalize(source))
}
// url() dependencies can be inlined before the bundle is produced.
for (const item of assets.values()) {
  if (item.package || !item.path.endsWith('.css')) continue
  const source = path.join(root,item.path)
  for (const [,url] of fs.readFileSync(source,'utf8').matchAll(/url\(\s*["']?(\.\.?\/[^"')?#\s]+)/g))
    input(path.resolve(path.dirname(source),url))
}
const outputs = new Map()
for (const file of result.output) {
  const name = file.fileName
  if (outputs.has(name)) throw Error('duplicate output')
  const bytes = file.type === 'chunk' ? file.code : file.source
  const entry = { sha256: digest(bytes), type: file.type }
  if (file.type === 'chunk') {
    const packages = new Set()
    const virtual = []
    const embedded = new Set()
    for (const [id, info] of Object.entries(file.modules)) {
      if (!info.renderedLength) continue
      const source = id.split('?')[0]
      if (!path.isAbsolute(source)) {
        const stable = id.replaceAll('\\','/').replaceAll(root.replaceAll('\\','/'),'./')
        const visible = stable.replace(/^\0/,'')
        virtual.push({id_sha256:digest(stable), name:/^[a-zA-Z0-9@._:-][a-zA-Z0-9@._:/-]{0,199}$/.test(visible)
          && !/^[A-Za-z]:/.test(visible) ? visible : null, rendered:info.renderedLength,
          code_sha256:typeof info.code==='string'?digest(info.code):null})
        continue
      }
      const file = path.normalize(source)
      const {key} = owner(file)
      if (key) packages.add(key)
      if (id.includes('?raw') || id.includes('?url') || !/\.[cm]?[jt]sx?$/i.test(file))
        embedded.add(input(file))
    }
    entry.packages = [...packages].sort()
    entry.virtual_modules = virtual.length
    entry.virtual = virtual.sort((a,b) => compare(a.id_sha256,b.id_sha256))
    entry.embedded = [...embedded].sort()
    entry.emitted = [...new Set([...(file.viteMetadata?.importedCss || []),
      ...(file.viteMetadata?.importedAssets || [])])].sort()
  }
  outputs.set(name, entry)
}
// Workers have separate module graphs. Match copied Wasm by actual bytes,
// retaining every owner when separate archives contain identical modules.
const wasmDigests = new Set([...outputs].filter(([name]) => name.endsWith('.wasm'))
  .map(([,entry]) => entry.sha256))
function findWasm(dir) {
  for (const item of fs.readdirSync(dir, {withFileTypes:true})) {
    const file = path.join(dir,item.name)
    if (item.isDirectory()) findWasm(file)
    else if (item.isFile() && item.name.endsWith('.wasm') &&
             wasmDigests.has(digest(fs.readFileSync(file)))) input(file)
  }
}
if (wasmDigests.size) {
  findWasm(path.join(app,'src'))
  for (const dir of owners.keys()) findWasm(dir)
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
for (const entry of outputs.values()) {
  if (entry.emitted?.some(name => !outputs.has(name))) throw Error('missing referenced asset')
  if (entry.type==='asset')
    entry.inputs = [...assets].filter(([,info]) => info.sha256===entry.sha256).map(([ref])=>ref).sort()
}
console.log(JSON.stringify({ scope: 'desktop-delivery/2', lock_sha256: digest(lock),
  assets:sorted(assets), outputs:sorted(outputs) }, null, 2))
