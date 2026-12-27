// Injected only by the unconfigured, packaged main window.
(() => {
  if (window.top !== window || window.triAI || window.triAIRepositories || window.triAISetup) return
  const url = new URL(window.location.href)
  const origin = url.protocol + '//' + url.host
  const root = url.protocol === 'tauri:' && url.pathname === ''
  if (!['tauri://localhost','http://tauri.localhost','https://tauri.localhost'].includes(origin) ||
      url.username || url.password || url.href.split('#')[0].includes('?') ||
      !(root || url.pathname === '/' || url.pathname === '/index.html')) return

  const issue = 'ok'/*SETUP_ISSUE*/
  if (issue !== 'ok') {
    Object.defineProperty(window, 'triAISetup', {value:Object.freeze({issue})})
    return
  }
  const buildEnabled = false/*BUILD_ENABLED*/
  const publishedOnly = false/*PUBLISHED_ONLY*/
  const freshSelection = false/*FRESH_SELECTION*/
  const openEnabled = false/*OPEN_ENABLED*/
  const apiBinding = false/*API_BINDING*/
  let retired = false
  let busy = false
  let savedPair = false
  window.addEventListener('pagehide', () => { retired = true }, {once:true})
  const errors = new Set(['BUSY','FORBIDDEN','BAD_FRAME','UNAVAILABLE','BAD_REPOSITORY','DUPLICATE','LIMIT','STALE'])
  const buildErrors = new Set(['BUSY','FORBIDDEN','BAD_FRAME','UNAVAILABLE','STALE'])
  const encoder = new TextEncoder()
  const label = value => typeof value === 'string' && value.length > 0 && value.length <= 255 &&
    value.trim() === value && !/[\p{Cc}\p{Cs}\u061c\u200b-\u200f\u2028-\u202e\u2060-\u206f\ufeff]/u.test(value) &&
    encoder.encode(value).length <= 255
  const basename = name => label(name) && name !== '.' && name !== '..' && !/[\\/:]/.test(name)
  const branchName = name => label(name) && !name.startsWith('-') && !name.startsWith('refs/') &&
    name !== 'HEAD' && name !== '@' && !name.includes('..') && !name.includes('@{') &&
    !name.endsWith('.') && !/[ ~^:?*\[\\]/.test(name) && name.split('/').length <= 32 &&
    name.split('/').every(part => part && !part.startsWith('.') && !part.endsWith('.lock'))
  const oid = value => typeof value === 'string' && !/^0+$/.test(value) &&
    /^(?:[a-f0-9]{40}|[a-f0-9]{64})$/.test(value)
  const exact = (value, keys) => value && typeof value === 'object' && !Array.isArray(value) &&
    Object.keys(value).length === keys.length && keys.every(key => Object.hasOwn(value,key))

  // Copy the two allowed fields before invoking native code. A web page
  // cannot supply repository names, identities, local paths or file options.
  function selections(rows, summary) {
    if (!Array.isArray(rows) || rows.length < 1 || rows.length > 2) throw new Error('BAD_FRAME')
    const keys = summary ? ['name','branch','commit'] : ['branch','commit']
    const result = []
    for (const row of rows) {
      if (!exact(row,keys)) throw new Error('BAD_FRAME')
      const {branch,commit} = row
      if (!branchName(branch) || !oid(commit)) throw new Error('BAD_FRAME')
      if (summary) {
        const name = row.name
        if (!basename(name)) throw new Error('BAD_FRAME')
        result.push({name,branch,commit})
      } else result.push({branch,commit})
    }
    return result
  }
  async function invoke(action, args) {
    if (retired) throw new Error('FORBIDDEN')
    if (args.length !== (action === 'save' ? 1 : 0)) throw new Error('BAD_FRAME')
    if (busy) throw new Error('BUSY')
    if (action !== 'saved' && window.navigator?.userActivation?.isActive === false) throw new Error('FORBIDDEN')
    const building = action === 'build' || action === 'buildApi'
    if (action === 'buildApi' && !savedPair) throw new Error('STALE')
    const requested = action === 'save' ? selections(args[0], false) : null
    // Native saved() and clear() discard picker grants before touching disk.
    // Reloading an identical summary must never restore those grants.
    if (!building) savedPair = false
    busy = true
    let result
    try {
      switch (action) {
        case 'pick': result = await window.__TAURI_INTERNALS__.invoke('triai_setup_pick', {}); break
        case 'clear': result = await window.__TAURI_INTERNALS__.invoke('triai_setup_clear', {}); break
        case 'save': result = await window.__TAURI_INTERNALS__.invoke('triai_setup_save', {selections:requested}); break
        case 'saved': result = await window.__TAURI_INTERNALS__.invoke('triai_setup_saved', {}); break
        case 'build':
        case 'buildApi':
          result = await window.__TAURI_INTERNALS__.invoke('triai_setup_build',
            action === 'buildApi' ? {binding:'api-slot/1'} : {})
          break
        case 'open': result = await window.__TAURI_INTERNALS__.invoke('triai_setup_open', {}); break
        default: throw 'BAD_FRAME'
      }
    } catch (code) {
      if (code === 'FORBIDDEN') retired = true
      if (code === 'STALE') savedPair = false
      if (code === 'REOPEN_REQUIRED' && (building || action === 'open')) {
        const active = !retired && window.top === window && !window.triAI && !window.triAIRepositories
        retired = true
        savedPair = false
        throw new Error(active ? 'REOPEN_REQUIRED' : 'FORBIDDEN')
      }
      const allowed = building || action === 'open' ? buildErrors : errors
      throw new Error(retired ? 'FORBIDDEN' : allowed.has(code) ? code : 'UNAVAILABLE')
    } finally {
      busy = false
    }
    if (retired) throw new Error('FORBIDDEN')
    if (building) {
      savedPair = false
      if (!exact(result,['files','spans'])) throw new Error('BAD_FRAME')
      const {files,spans} = result
      if (!Number.isSafeInteger(files) || files < 0 || !Number.isSafeInteger(spans) || spans < 0) {
        throw new Error('BAD_FRAME')
      }
      return {files,spans}
    }
    if (action === 'clear' || action === 'open') {
      if (result !== true) throw new Error('BAD_FRAME')
      return true
    }
    if (result === null && action !== 'save') return null
    if (action === 'save' || action === 'saved') {
      if (!exact(result,['repositories'])) throw new Error('BAD_FRAME')
      const repositories = selections(result.repositories, true)
      if (requested && (requested.length !== repositories.length ||
          requested.some(({branch,commit},i) => branch !== repositories[i].branch || commit !== repositories[i].commit))) {
        throw new Error('BAD_FRAME')
      }
      savedPair = action === 'save' && repositories.length === 2
      return {repositories}
    }
    if (!exact(result,['name','branches']) || !basename(result.name) ||
        !Array.isArray(result.branches) || !result.branches.length || result.branches.length > 512 ||
        result.branches.some(branch => !exact(branch,['name','commit']) ||
          !branchName(branch.name) || !oid(branch.commit))) {
      throw new Error('BAD_FRAME')
    }
    return result
  }
  if (publishedOnly) {
    Object.defineProperty(window, 'triAISetup', {value:Object.freeze({
      publishedOnly:true,
      saved: (...args) => invoke('saved', args),
    })})
    return
  }
  Object.defineProperty(window, 'triAISetup', {value:Object.freeze({
    pick: (...args) => invoke('pick', args),
    clear: (...args) => invoke('clear', args),
    save: (...args) => invoke('save', args),
    saved: (...args) => invoke('saved', args),
    ...(buildEnabled && !openEnabled ? {build: (...args) => invoke('build', args)} : {}),
    ...(apiBinding && buildEnabled && freshSelection && !openEnabled ? {buildApi: (...args) => invoke('buildApi', args)} : {}),
    ...(buildEnabled && !openEnabled && freshSelection ? {requiresFreshSelection:true} : {}),
    ...(openEnabled && !buildEnabled ? {open: (...args) => invoke('open', args)} : {}),
  })})
})()
