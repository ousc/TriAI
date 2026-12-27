(() => {
  // Only diagnose an empty mount. Never replace an already running page.
  function diagnose() {
    const root = document.getElementById('root')
    if (!document.body || root?.hasChildNodes()) return
    const panel = document.createElement('main')
    panel.id = 'triai-startup-failure'
    panel.setAttribute('role', 'alert')
    panel.textContent = '页面加载失败。'
    if (!document.getElementById(panel.id)) document.body.appendChild(panel)
  }
  window.addEventListener('DOMContentLoaded', () => {
    const root = document.getElementById('root')
    if (!root) return diagnose()
    if (root.hasChildNodes()) return
    const timer = window.setTimeout(diagnose, 10000)
    const observer = new MutationObserver(() => {
      if (!root.hasChildNodes()) return
      window.clearTimeout(timer)
      document.getElementById('triai-startup-failure')?.remove()
      observer.disconnect()
    })
    observer.observe(root, { childList: true })
  }, { once: true })
})()
