settings => {
  const reader = window.triAI
  if (window.top !== window || !reader || reader.workspace !== settings.workspace ||
      reader.generation !== settings.generation || 'triAIHoney' in window) return
  const lifetime = new AbortController()
  let current
  function retire() {
    if (lifetime.signal.aborted) return
    if (current) {
      const frame={id:current,op:'cancel'}
      void window.__TAURI_INTERNALS__.invoke('triai_honey_file',{frame}).catch(()=>{})
    }
    lifetime.abort()
  }
  reader.subscribe(event => { if (event !== 'connected') retire() })
  window.addEventListener('pagehide', retire, {once:true})
  async function invoke(frame) {
    if (lifetime.signal.aborted || window.triAI !== reader) throw new Error('FORBIDDEN')
    try {
      const reply = await window.__TAURI_INTERNALS__.invoke('triai_honey_file', {frame})
      if (lifetime.signal.aborted || window.triAI !== reader) throw new Error('FORBIDDEN')
      return reply
    } catch (code) {
      if (code === 'FORBIDDEN' || code === 'UNAUTHORIZED') retire()
      throw new Error(['CANCELLED','EXISTS','BUSY','BAD_SOURCE','INCOMPLETE','REPLAY_MISMATCH'].includes(code)
        ? code : lifetime.signal.aborted ? 'FORBIDDEN' : 'UNAVAILABLE')
    }
  }
  Object.defineProperty(window,'triAIHoney',{value:Object.freeze({
    ...settings, grant:lifetime.signal,
    run(id,op,binding) {
      if ((op !== 'export' && op !== 'replay') || !settings[op] ||
          binding?.workspace !== settings.workspace || binding.release !== settings.release ||
          binding.honey_id !== settings.honey_id || navigator.userActivation?.isActive === false)
        throw new Error('FORBIDDEN')
      if (current) throw new Error('BUSY')
      current=id
      return invoke({id,op,binding}).finally(()=>{current=undefined})
    },
    progress:id=>invoke({id,op:'progress'}),
    cancel:id=>invoke({id,op:'cancel'}),
  })})
}
