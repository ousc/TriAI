// Offline review material only. Read data files, never load package code.
// node tools/release/resources/frontend_notices.cjs [--texts | --output NEW_DIR]
'use strict'

const fs = require('node:fs')
const path = require('node:path')
const { createHash } = require('node:crypto')
const { TextDecoder } = require('node:util')

const ROOT = path.resolve(__dirname, '../../..')
const text = new TextDecoder('utf-8', { fatal: true })
const hash = bytes => createHash('sha256').update(bytes).digest('hex')
const check = (ok, reason) => { if (!ok) throw new Error(reason) }
const license = /^(?:licen[sc]es?|copying)(?:[ ._-].+)?$/i
const notice = /^(?:notices?|copyright|third[ _-]?party(?:[ _-]?(?:notices?|licen[sc]es?)(?:text)?)?)(?:[ ._-].+)?$/i

function entry(parent, name, directory) {
  check(name && !/[\\/\x00-\x1f:]/.test(name) && !['.', '..'].includes(name), 'unsafe component')
  const file = path.join(parent, name)
  const stat = fs.lstatSync(file)
  check(!stat.isSymbolicLink() && (directory ? stat.isDirectory() : stat.isFile())
    && fs.realpathSync.native(file) === file, 'redirected or special entry')
  return file
}

function read(parent, name) {
  const file = entry(parent, name, false)
  const fd = fs.openSync(file, fs.constants.O_RDONLY | (fs.constants.O_NOFOLLOW || 0) | (fs.constants.O_NONBLOCK || 0))
  try {
    const before = fs.fstatSync(fd)
    check(before.isFile() && before.size > 0 && before.size <= 8 * 1024 * 1024, 'invalid file size')
    const bytes = fs.readFileSync(fd)
    const after = fs.lstatSync(file)
    check(before.dev === after.dev && before.ino === after.ino && before.ctimeMs === after.ctimeMs
      && bytes.length === before.size && !bytes.includes(0) && text.decode(bytes).trim(), 'invalid or changed file')
    return bytes
  } finally {
    fs.closeSync(fd)
  }
}

// The workspace pins pnpm 8 and has no YAML library. Accept only its v6
// registry snapshot layout. Unknown package keys and resolutions fail closed.
function snapshots(bytes) {
  const lines = text.decode(bytes).split(/\r?\n/)
  check(lines[0] === "lockfileVersion: '6.0'" && lines.includes('packages:'), 'expected pnpm lock v6')
  const packages = new Map()
  let row
  for (const line of lines.slice(lines.indexOf('packages:') + 1)) {
    if (!line.trim()) continue
    if (/^  \S/.test(line)) {
      const match = /^  \/((?:@[a-z0-9][a-z0-9.-]*\/)?[a-z0-9][a-z0-9.-]*)@(\d+\.\d+\.\d+)((?:\([a-zA-Z0-9@./_-]+\))*):$/.exec(line)
      check(match, 'unsupported locked package')
      const [, name, version, peers] = match
      const key = name + '@' + version + peers
      check(!packages.has(key), 'duplicate package ' + key)
      row = { key, name, version, usage: 'shared', optional: false }
      packages.set(key, row)
      continue
    }
    check(row && line.startsWith('    '), 'unexpected lock structure')
    if (line.startsWith('    resolution:')) {
      const match = /^    resolution: \{integrity: (sha512-[A-Za-z0-9+/]{86}==)\}$/.exec(line)
      check(!row.integrity && match, 'unsupported integrity for ' + row.key)
      row.integrity = match[1]
    } else if (line === '    dev: true') row.usage = 'development'
    else if (line === '    dev: false') row.usage = 'production'
    else if (line === '    optional: true') row.optional = true
    else if (line === '    bundledDependencies:' || line === '    bundleDependencies:') row.bundled = true
    else {
      const constraint = /^    (os|cpu|libc): \[([a-z0-9, ]+)\]$/.exec(line)
      if (constraint) row[constraint[1]] = constraint[2].split(', ')
    }
  }
  check(packages.size && [...packages.values()].every(p => p.integrity), 'incomplete registry lock')
  return packages
}

function findPackage(store, dirs, row) {
  const name = row.key.replaceAll('/', '+').replaceAll(')(', '_').replace('(', '_').replace(/\)$/, '')
  // pnpm shortens lengthy peer suffixes. Never select among multiple matches.
  const candidates = dirs.filter(d => d === name || (name.length > 120 && d.length === 120
    && /_[a-z2-7]{26}$/.test(d) && name.startsWith(d.slice(0, -27))))
  if (!candidates.length) return null
  check(candidates.length === 1, 'ambiguous peer package')
  let dir = entry(entry(store, candidates[0], true), 'node_modules', true)
  for (const part of row.name.split('/')) dir = entry(dir, part, true)
  return dir
}

function collect(root = ROOT) {
  root = fs.realpathSync.native(root)
  const lock = read(root, 'pnpm-lock.yaml')
  const rows = snapshots(lock)
  const gaps = []
  const chunks = []
  let store, installed, storeLock, dirs = []
  try {
    store = entry(entry(root, 'node_modules', true), '.pnpm', true)
    dirs = fs.readdirSync(store).sort()
    storeLock = read(store, 'lock.yaml')
    installed = snapshots(storeLock)
  } catch (error) {
    gaps.push({ reason: error.code === 'ENOENT' ? 'store_or_lock_missing' : 'store_or_lock_invalid' })
  }
  if (installed) {
    for (const key of installed.keys()) {
      if (!rows.has(key)) gaps.push({ key, reason: 'not_in_workspace_lock' })
    }
  }
  let total = 0
  for (const row of rows.values()) {
    const gap = reason => gaps.push({ key: row.key, reason })
    row.notices = []
    row.installed = false
    row.source = 'npm:' + row.name + '@' + row.version
    if (row.bundled) gap('bundled_dependencies_need_review')
    if (installed && installed.get(row.key)?.integrity !== row.integrity) gap('store_lock_mismatch')
    try {
      const dir = store && findPackage(store, dirs, row)
      if (!dir) {
        gap(row.optional ? 'optional_not_installed' : 'not_installed')
        continue
      }
      const manifest = read(dir, 'package.json')
      const pkg = JSON.parse(text.decode(manifest))
      if (pkg.name !== row.name || pkg.version !== row.version) {
        gap('package_identity_mismatch')
        continue
      }
      row.installed = true
      row.package_sha256 = hash(manifest)
      row.declared_license = typeof pkg.license === 'string' ? pkg.license : null
      if (!row.declared_license?.trim() || /^UNLICENSED$/i.test(row.declared_license)) gap('license_declaration_missing_or_restricted')
      let visited = 0
      function scan(parent, prefix, depth) {
        for (const name of fs.readdirSync(parent).sort()) {
          check(++visited <= 100000 && depth <= 24, 'package too large')
          // pnpm links may point to a different installed version. The offline
          // archive verifier reads bundled packages from the pinned tarball.
          if (name === 'node_modules') continue
          const file = path.join(parent, name)
          const meta = fs.lstatSync(file)
          if (meta.isSymbolicLink()) { gap('redirected_member'); continue }
          if (meta.isDirectory()) {
            scan(entry(parent, name, true), prefix + name + '/', depth + 1)
            continue
          }
          if (!license.test(name) && !notice.test(name) && !/^licenses?\//i.test(prefix)) continue
          try {
            const data = read(parent, name)
            total += data.length
            check(total <= 64 * 1024 * 1024, 'notice limit exceeded')
            const relative = prefix + name
            row.notices.push({ path: relative, sha256: hash(data), bytes: data.length })
            chunks.push(Buffer.from(row.key + ' / ' + relative + '\n\n'), data, Buffer.from('\n\n'))
          } catch {
            gap('notice_unreadable')
          }
        }
      }
      scan(dir, '', 0)
      if (!row.notices.some(item => !item.path.includes('/') && license.test(item.path))) gap('root_license_missing')
    } catch {
      gap('package_unreadable')
    }
  }
  const packages = [...rows.values()]
  const notices = Buffer.concat(chunks)
  const summary = { locked: packages.length, installed: packages.filter(p => p.installed).length,
    with_notices: packages.filter(p => p.notices.length).length,
    texts: packages.reduce((n, p) => n + p.notices.length, 0), gaps: gaps.length }
  const report = { schema: 'triai-frontend-notices/1', lock_sha256: hash(lock),
    installed_lock_sha256: storeLock ? hash(storeLock) : null, archive_integrity_checked: false,
    notices_sha256: hash(notices), packages, gaps, summary }
  return { report, notices }
}

module.exports = { collect, snapshots, findPackage }
if (require.main === module) {
  const args = process.argv.slice(2)
  check(!args.length || (args.length === 1 && args[0] === '--texts') ||
    (args.length === 2 && args[0] === '--output'), 'expected --texts or --output NEW_DIR')
  const { report, notices } = collect()
  if (!args.length) process.stdout.write(JSON.stringify(report, null, 2) + '\n')
  else if (args[0] === '--texts') process.stdout.write(notices)
  else {
    const directory = path.resolve(args[1])
    fs.mkdirSync(directory, { mode: 0o700 })
    const options = { flag: 'wx', mode: 0o600 }
    fs.writeFileSync(path.join(directory, 'frontend.txt'), notices, options)
    fs.writeFileSync(path.join(directory, 'frontend.json'), JSON.stringify(report, null, 2) + '\n', options)
    process.stdout.write(JSON.stringify(report.summary) + '\n')
  }
}
