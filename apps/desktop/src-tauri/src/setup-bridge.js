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
  const managedBuild = false/*FRESH_SELECTION*/
  const openEnabled = false/*OPEN_ENABLED*/
  const apiBinding = false/*API_BINDING*/
  let retired = false
  // A verified saved response permits one immediate continuation only.
  let continuation = ''
  let continuationUntil = 0
  let busy = false
  let savedPair = false
  window.addEventListener('pagehide', () => { retired = true }, {once:true})
  const errors = new Set(['BUSY','FORBIDDEN','BAD_FRAME','UNAVAILABLE','BAD_REPOSITORY','NO_REPOSITORIES','DUPLICATE','LIMIT','STALE'])
  const buildErrors = new Set([
    'BUSY','FORBIDDEN','BAD_FRAME','UNAVAILABLE','STALE','ARGUMENTS','BAD_PROFILE',
    'NO_GRANT','OVERLAP','STORE_INSIDE_REPOSITORY','GRAMMAR','BUILD','INVALID_INVENTORY',
    'REVOKED','STORE_PATH','STORE_MODEL','STORE_CHANGED','STORE_EXISTS','STORE_INIT',
    'STORE_OBJECTS','STORE_OPEN','STORE_PACKAGE','STORE_PARENT','STORE_POLICY',
    'STORE_PUBLISH','STORE_STAGE','STORE_SYNC','STORE_TARGET','STORE_WRITE',
    'BOOTSTRAP_TIMEOUT','BOOTSTRAP_LAUNCH','BOOTSTRAP_EXIT',
    'NO_SOURCES','INVALID_SOURCES','OFFLINE'
  ])
  const encoder = new TextEncoder()
  const checkPayload = rows => {
    if (encoder.encode(JSON.stringify(rows)).length > 16 * 1024 * 1024) throw new Error('LIMIT')
  }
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

  // Directory filters apply only inside repositories already authorized by the host.
  function dirs(values) {
    if (!Array.isArray(values) || values.some(v => typeof v!=='string') ||
        new Set(values).size!==values.length) throw new Error('BAD_FRAME')
    return [...values]
  }
  function selections(rows, summary) {
    if (!Array.isArray(rows) || rows.length < 1) throw new Error('BAD_FRAME')
    const keys = summary ? ['name','branch','commit'] : ['branch','commit']
    const result = []
    for (const row of rows) {
      if (!exact(row,keys) && !exact(row,[...keys,'includeDirs'])) throw new Error('BAD_FRAME')
      const {branch,commit} = row
      if (!branchName(branch) || !oid(commit)) throw new Error('BAD_FRAME')
      if (summary) {
        const name = row.name
        if (!basename(name)) throw new Error('BAD_FRAME')
        result.push({name,branch,commit})
      } else result.push({branch,commit})
      if (Object.hasOwn(row,'includeDirs')) {
        const includeDirs = dirs(row.includeDirs)
        if (includeDirs.length) result[result.length-1].includeDirs=includeDirs
      }
    }
    checkPayload(result)
    return result
  }
  async function invoke(action, args) {
    if (retired) throw new Error('FORBIDDEN')
    if (!(action==='importGit'&&args.length===2) && args.length !== (action === 'save' || action === 'importGit' ? 1 : 0)) throw new Error('BAD_FRAME')
    if (busy) throw new Error('BUSY')
    const continuing = continuation === action || (continuation === 'build' && action === 'buildApi' && savedPair)
    continuation = ''
    if ((!continuing || Date.now() > continuationUntil) && action !== 'saved' && window.navigator?.userActivation?.isActive === false) throw new Error('FORBIDDEN')
    const building = action === 'build' || action === 'buildApi'
    if (action === 'buildApi' && !savedPair) throw new Error('STALE')
    const requested = action === 'save' ? selections(args[0], false) : null
    let urls
    if (action === 'importGit') {
      if (!Array.isArray(args[0]) || !args[0].length) throw new Error('BAD_FRAME')
      urls = Array.from(args[0])
      if (urls.some(url => typeof url !== 'string' || !url.length || url.length > 1024)) throw new Error('BAD_FRAME')
      checkPayload(urls)
      if(args.length===2&&(urls.length!==1||!exact(args[1],['branch','commit'])||!branchName(args[1].branch)||!oid(args[1].commit)))throw new Error('BAD_FRAME')
    }
    // Native saved() and clear() discard picker grants before touching disk.
    // Reloading an identical summary must never restore those grants.
    if (!building) savedPair = false
    busy = true
    let result
    try {
      switch (action) {
        case 'pick': result = await window.__TAURI_INTERNALS__.invoke('triai_setup_pick', {}); break
        case 'scan': result = await window.__TAURI_INTERNALS__.invoke('triai_setup_pick', {scan:true}); break
        case 'pickMany': result = await window.__TAURI_INTERNALS__.invoke('triai_setup_pick', {many:true}); break
        case 'importGit': result = await window.__TAURI_INTERNALS__.invoke('triai_setup_pick', {urls,...args[1]}); break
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
          requested.some(({branch,commit,includeDirs},i) => JSON.stringify(includeDirs)!==JSON.stringify(repositories[i].includeDirs) || branch !== repositories[i].branch || commit !== repositories[i].commit))) {
        throw new Error('BAD_FRAME')
      }
      savedPair = action === 'save' && repositories.length === 2
      continuation = action === 'saved' && openEnabled ? 'open' :
        buildEnabled && (action === 'save' || managedBuild) ? 'build' : ''
      continuationUntil = Date.now() + 5000
      return {repositories}
    }
    const batch = action === 'pick' ? [result] : result
    if (!Array.isArray(batch) || !batch.length || (urls && urls.length !== batch.length) ||
        batch.some(row => !exact(row,['name','branches']) || !basename(row.name) ||
          !Array.isArray(row.branches) || !row.branches.length || row.branches.length > 512 ||
          row.branches.some(branch => !exact(branch,['name','commit']) ||
            !branchName(branch.name) || !oid(branch.commit)))) {
      throw new Error('BAD_FRAME')
    }
    if ((action === 'pick' || action === 'importGit') && buildEnabled) {
      continuation = 'save'
      continuationUntil = Date.now() + 5000
    }
    return result
  }
  // Separate capability for an installed reader. The original picker remains
  // retired after promotion. Only this draft may be cleared, never the store.
  if (buildEnabled || openEnabled) {
    let stopped = false, writing = false
    window.addEventListener('pagehide', () => { stopped=true }, {once:true})
    const extend = async (op, params={}) => {
      const reader = window.triAI
      if (stopped || reader?.desktopStore !== true) throw new Error('FORBIDDEN')
      if (writing && op !== 'published') throw new Error('BUSY')
      if (op === 'pick' && window.navigator?.userActivation?.isActive === false)
        throw new Error('FORBIDDEN')
      if (op !== 'published') writing = true
      try {
        const value = await window.__TAURI_INTERNALS__.invoke('triai_setup_extend',{op,params})
        if (stopped || window.triAI !== reader) throw 'FORBIDDEN'
        return value
      } catch(code) {
        throw new Error(errors.has(code)||buildErrors.has(code)||code==='CANCELLED'||code==='LAST_REPOSITORY'?code:'UNAVAILABLE')
      } finally {
        if (op !== 'published') writing = false
      }
    }
    Object.defineProperty(window, 'triAIExtension', {value:Object.freeze({
      requiresFreshSelection:true,
      pick: () => extend('pick'),
      pickMany: () => extend('pick',{many:true}),
      scan: () => extend('pick',{scan:true}),
      importGit: (urls,pin) => {
        if(pin===undefined)return extend('pick',{urls})
        if(!Array.isArray(urls)||urls.length!==1||!exact(pin,['branch','commit'])||!branchName(pin.branch)||!oid(pin.commit))throw new Error('BAD_FRAME')
        return extend('pick',{urls,branch:pin.branch,commit:pin.commit})
      },
      clear: () => extend('clear'),
      save: rows => extend('save',{selections:selections(rows,false)}),
      saved: () => extend('saved'),
      published: () => extend('published'),
      rebuild: () => {
        const {workspace,generation} = window.triAI
        return extend('rebuild',{workspace,generation})
      },
      scope: (index,row,includeDirs) => {
        if (!Number.isSafeInteger(index) || index < 0) throw new Error('BAD_FRAME')
        const {workspace,generation} = window.triAI
        return extend('scope',{workspace,generation,index,row:selections([row],true)[0],includeDirs:dirs(includeDirs)})
      },
      remove: (index,row) => {
        if (!Number.isSafeInteger(index) || index < 0) throw new Error('BAD_FRAME')
        const {workspace,generation} = window.triAI
        return extend('remove',{workspace,generation,index,row:selections([row],true)[0]})
      },
      build: () => extend('build'),
    })})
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
    scan: (...args) => invoke('scan', args),
    pickMany: (...args) => invoke('pickMany', args),
    importGit: (...args) => invoke('importGit', args),
    clear: (...args) => invoke('clear', args),
    save: (...args) => invoke('save', args),
    saved: (...args) => invoke('saved', args),
    ...(buildEnabled && !openEnabled ? {build: (...args) => invoke('build', args)} : {}),
    ...(apiBinding && buildEnabled && managedBuild && !openEnabled ? {buildApi: (...args) => invoke('buildApi', args)} : {}),
    ...(buildEnabled && !openEnabled && managedBuild ? {managedBuild:true} : {}),
    ...(openEnabled && !buildEnabled ? {open: (...args) => invoke('open', args)} : {}),
  })})
})()
