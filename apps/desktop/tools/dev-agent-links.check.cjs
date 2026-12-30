// Run against the browser-mode Vite server with playwright on NODE_PATH.
// A fresh browser context owns every database and approval in this check.
const {chromium} = require('playwright')
const assert = require('node:assert/strict')

async function check() {
  const browser = await chromium.launch(process.env.CHROME_CHANNEL ? {channel: process.env.CHROME_CHANNEL} : {})
  try {
    const context = await browser.newContext()
    const page = await context.newPage()
    await page.addInitScript(() => performance.setResourceTimingBufferSize(10000))
    page.setDefaultTimeout(15000)
    await page.goto('http://127.0.0.1:5178/')
    await page.waitForFunction(() => performance.getEntriesByType('resource')
      .some(({name}) => new URL(name).pathname === '/src/pages/assistant/desktopTools.tsx'))
    const ids = await page.evaluate(async () => {
      const {selectionTools} = await import('/src/pages/assistant/selectionTools.ts')
      const {entry} = await import('/src/pages/documents/library.ts')
      const {links} = await import('/src/pages/documents/linkStore.ts')
      const desktop = performance.getEntriesByType('resource')
        .find(({name}) => new URL(name).pathname === '/src/pages/assistant/desktopTools.tsx')
      const {approved} = await import(desktop.name)
      const commit = '1'.repeat(40)
      const scope = JSON.stringify(['workspace', 'repo', commit])
      const changes = []
      window.addEventListener('triai:source-links', event => changes.push(event.detail))
      const expect = (ok, label) => { if (!ok) throw Error(label) }
      const guide = await entry('guide.md', 'Guide\nRead the specification.')
      const spec = await entry('spec.md', 'Spec\nRead this API.')
      const code = await entry('api.cj', 'package demo\nfunc lookup() {}')
      const signal = new AbortController().signal

      async function prepare(file, target, mode) {
        const files = new Map([[file.name, file], [target.name, target]])
        const from = file.md.indexOf('\n') + 1
        const selection = {start:2, end:2, from, to:from + 4, quote:file.md.slice(from, from+4)}
        const tools = selectionTools({scope,file,selection,paths:[...files.keys()],load:async p=>files.get(p)},
          'builtin', async (action,args,abort) => {
            expect(args.commit === commit, 'approval missing commit')
            if (action !== 'source.link') return true
            if (mode === 'dialog') return approved(action, args, abort)
            if (mode === 'drift') files.set(target.name, await entry(target.name,target.md + '!'))
            return true
          })
        const {handle} = await tools('source.read', {path:target.name,start:2,end:2}, signal)
        expect(handle, 'missing span')
        return {tools,save:()=>tools('source.link',{kind:'引用',handle},signal)}
      }

      const stale = await prepare(guide, spec, 'drift')
      await stale.save().then(() => { throw Error('stale span accepted') }, error => {
        expect(error.message === '片段已变化', 'unexpected stale response')
      })
      expect(!(await links(scope)).length && changes.length === 0, 'stale write')
      const request = await prepare(guide,spec,'dialog')
      // Playwright chooses the actual modal actions from outside the page.
      window.checkAgentLinks = async () => {
        const refused = await request.save()
        expect(refused.error && (await request.save()).error, 'refusal did not stop the run')
        expect(!(await links(scope)).length && changes.length === 0, 'refusal persisted')
        const results = []
        for (const [file,target,mode] of [[guide,spec,'dialog'],[spec,code],[code,guide]]) {
          const {tools,save} = await prepare(file,target,mode)
          const row = await save()
          expect(row.saved && row.commit === commit && row.origin === 'agent', 'save receipt')
          const {items} = await tools('source.links',{path:target.name},signal)
          expect(items.some(item => item.id === row.id && item.from.path === file.name &&
            item.to.path === target.name && item.provider === 'builtin'), 'target backlink')
          results.push(row.id)
        }
        expect(changes.length === 3 && changes.every(value => value === scope), 'commit events')
        return results
      }
      return {scope, other:JSON.stringify(['workspace','repo','2'.repeat(40)])}
    })
    const [saved] = await Promise.all([
      page.evaluate(() => window.checkAgentLinks()),
      (async () => {
        const dialog = page.locator('[data-call-id="desktop"]')
        await dialog.getByRole('button',{name:'拒绝',exact:true}).click()
        await dialog.getByRole('button',{name:'仅允许本次',exact:true}).click()
      })(),
    ])
    assert.equal(new Set(saved).size, 3)
    await page.reload()
    await page.evaluate(async ({scope,other,saved}) => {
      const {links} = await import('/src/pages/documents/linkStore.ts')
      if ((await links(other)).length) throw Error('scope leak')
      const rows = await links(scope)
      if (rows.length !== 3 || rows.some(row => !saved.includes(row.id) ||
        row.origin !== 'agent' || row.provider !== 'builtin' || !row.selections?.length)) {
        throw Error('reload lost a persisted link')
      }
      await links(scope, saved[1])
    }, {...ids,saved})
    await page.reload()
    const remaining = await page.evaluate(async scope => {
      const {links} = await import('/src/pages/documents/linkStore.ts')
      return (await links(scope)).map(row => row.id)
    }, ids.scope)
    assert.deepEqual(remaining.sort(), [saved[0],saved[2]].sort())
    console.log('Agent links: approval, refusal, drift, three directions, reload, commit isolation, revocation OK')
  } finally {
    await browser.close()
  }
}

check().catch(error => { console.error(error); process.exitCode = 1 })
