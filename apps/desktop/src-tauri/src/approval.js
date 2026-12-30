// Installed as an initialization script in the main webview only. JS clients
// may observe the prompt or dismiss it; only a trusted click may persist a mode.
(() => {
  if (window.top !== window || window.triAIApproval) return
  const url = new URL(window.location.href)
  if (!['tauri://localhost','http://tauri.localhost','https://tauri.localhost'].includes(url.protocol+'//'+url.host)
    || url.username || url.password || url.href.split('#')[0].includes('?')
    || !['','/','/index.html'].includes(url.pathname)) return
  const key = '__QUERY_DECISION_KEY__'
  const subscribers = new Set()
  let active = null
  let leaving = false
  function update(next) {
    active = next && Object.freeze(next)
    for (const notify of subscribers) {
      try { notify() } catch { /* Never substitute another response. */ }
    }
  }
  function answer(mode) {
    if (!active || active.busy) return
    const {id,workspace} = active
    update({id,workspace,busy:true})
    window.__TAURI_INTERNALS__.invoke('triai_query_approval',{decision:{id,workspace,mode,key}})
      .catch(() => {
        if (active?.id === id) update({id,workspace,busy:false,failed:true})
      })
  }
  const labels = Object.freeze({local:'允许本地查询', isolated:'使用隔离模式', once:'仅本次隔离'})
  window.addEventListener('click',event => {
    if (!active || leaving || !event.isTrusted || event.button !== 0 || !document.hasFocus()) return
    const button = event.target?.closest?.('button[data-query-choice]')
    const mode = button?.dataset.queryChoice
    if (!button?.isConnected || button.disabled || !Object.hasOwn(labels,mode)
      || button.textContent.trim() !== labels[mode]
      || button.closest('[data-call-id]')?.dataset.callId !== active.id) return
    answer(mode)
  },true)
  window.addEventListener('pagehide',() => {
    leaving = true
    answer('once')
    subscribers.clear()
    active = null
  },{once:true})
  Object.defineProperty(window,'triAIApproval',{value:Object.freeze({
    show({id,workspace}) {
      if (leaving || active || typeof id !== 'string' || !/^[a-f0-9]{48}$/.test(id)
        || typeof workspace !== 'string' || !/^local-[a-f0-9]{64}$/.test(workspace)) return
      update({id,workspace,busy:false})
    },
    hide(id) { if (active?.id===id) update(null) },
    read:()=>active,
    subscribe(fn) {
      subscribers.add(fn)
      return ()=>{subscribers.delete(fn)}
    },
    dismiss:()=>answer('once'),
  })})
})()
