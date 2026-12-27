// Injected exclusively into the acceptance binary. The host checks navigation
// markers separately for each native WebView. No application IPC is added.
secondary => {
  if (window.top !== window) return
  const signal = path => location.replace(new URL(path, location.href).href)
  let stage = 'startup'
  const fail = () => signal('/__triai_failed_' + stage)
  const remote = 'https://127.0.0.1:48191/__triai_csp_denied.js'
  let unexpected = false
  let expected = false
  let confirm
  window.addEventListener('securitypolicyviolation', event => {
    if (expected && event.effectiveDirective?.startsWith('script-src') &&
        event.blockedURI?.startsWith(new URL(remote).origin) && event.disposition !== 'report') {
      confirm()
    } else {
      unexpected = true
    }
  })

  async function denied(command, body, acl = true) {
    stage = command.startsWith('plugin:fs') ? 'filesystem' :
      command.startsWith('plugin:shell') ? 'shell' : command
    try {
      await window.__TAURI_INTERNALS__.invoke(command, body)
    } catch (error) {
      // A failed transport or unregistered handler is not an ACL denial.
      if (!acl && error === 'UNAUTHORIZED') return
      if (acl && typeof error === 'string' && error.includes('not allowed') &&
          !error.includes('triai-private-canary') && !error.includes('private-offline-proof-81f2ebc9')) return
    }
    throw new Error()
  }

  async function commands() {
    if (window.triAI || window.triAIRepositories || window.triAISetup) throw new Error()
    await denied('triai_setup_pick', {})
    await denied('triai_setup_clear', {})
    await denied('triai_setup_save', {selections:[{branch:'main',commit:'a'.repeat(40)}]})
    await denied('triai_setup_saved', {})
    await denied('triai_setup_build', {})
    await denied('triai_setup_open', {})
    await denied('triai_position_source', {subject:{
      workspace:'offline', release:'a', file:'259', entity:'262', honey_id:'a'.repeat(64)
    }})
    const frame = {id:'1',op:'context',args:{workspace:'offline'}}
    await denied('triai_read', {frame}, secondary)
    await denied('triai_cancel', {id:'1'}, secondary)
    await denied('triai_repository_sync', {frame})
    await denied('triai_repository_task', {frame})
    await denied('triai_publication', {frame:{id:'publication-1',op:'history',args:{workspace:'offline'}}})
    await denied('triai_repository_directory', {frame:{
      id:'directory-1',op:'list_directory',args:{workspace:'offline',repository:'r',
        release:'a',path:'',cursor:null}
    }})
    await denied('triai_repository_source', {frame:{
      id:'source-1',op:'call_source',args:{workspace:'offline',repository:'r',
        release:'a',honey_id:'h',args:['1','2','3']}
    }})
    await denied('plugin:fs|read_text_file', {path:'triai-private-canary'})
    await denied('plugin:shell|execute', {program:'triai-private-canary',args:[]})
  }

  function bundled(raw) {
    const url = new URL(raw, document.baseURI)
    return url.protocol === location.protocol && url.host === location.host
  }
  function rendered() {
    const main = document.querySelector('#root main')
    if (!main || !main.textContent.trim() || !document.styleSheets.length) return false
    const scripts = Array.from(document.scripts, node => node.src).filter(Boolean)
    const sheets = Array.from(document.styleSheets, sheet => sheet.href).filter(Boolean)
    const files = performance.getEntriesByType('resource').map(file => file.name)
    return !unexpected && [...scripts, ...sheets, ...files].every(bundled) &&
      scripts.some(raw => /\/assets\/[^/]+\.js$/.test(raw)) &&
      sheets.some(raw => /\/assets\/[^/]+\.css$/.test(raw))
  }

  async function run() {
    if (secondary) {
      await commands()
      signal('/__triai_secondary_denied')
      return
    }
    stage = 'render'
    for (let i = 0; i < 150 && !rendered(); i++) {
      await new Promise(resolve => setTimeout(resolve, 100))
    }
    if (!rendered()) throw new Error()
    await commands()
    // A network error cannot pass this test. Require the engine's actual
    // enforcing CSP event for this cross-origin loopback script.
    stage = 'csp'
    const script = document.createElement('script')
    script.src = remote
    script.onload = fail
    await new Promise((resolve, reject) => {
      const deadline = setTimeout(reject, 5000)
      confirm = () => { clearTimeout(deadline); resolve() }
      expected = true
      document.head.appendChild(script)
    })
    expected = false
    script.remove()
    if (unexpected) throw new Error()
    stage = 'navigation'
    const before = location.href
    signal('/assets/__triai_outside_entry.js')
    await new Promise(resolve => setTimeout(resolve, 250))
    if (location.href !== before || unexpected) throw new Error()
    signal('/__triai_smoke_ready')
  }
  window.addEventListener('load', () => run().catch(fail), {once:true})
}
