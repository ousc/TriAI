import { useEffect, useRef } from 'react'
import { Maximize2, Minus, Square, X } from 'lucide-react'
import { Button } from '../../components/ui/Button'
import { diagnose } from '../../api/diagnostics'
import './window-controls.css'

type Action = 'drag' | 'minimize' | 'toggle' | 'close' | 'fullscreen'
type Bridge = { invoke(command: 'triai_window', args: {action: Action}): Promise<unknown> }

export function WindowControls() {
  const controls = useRef<HTMLDivElement>(null)
  const bridge = (window as Window & { __TAURI_INTERNALS__?: Bridge }).__TAURI_INTERNALS__
  const mac = /Mac/i.test(navigator.platform)

  useEffect(() => {
    const header = controls.current?.closest('header')
    if (!header || !bridge) return
    // Handle the second press before native dragging consumes the mouse-up.
    function press(event: MouseEvent) {
      if (event.defaultPrevented || event.button !== 0 || event.ctrlKey || event.metaKey
        || event.altKey || event.shiftKey || !(event.target instanceof Element)) return
      if (event.target.closest('button, a, input, select, textarea, [role="button"], [contenteditable="true"]')) return
      if (event.target !== header && !event.target.closest('.window-drag-space, .crumb, .preview-path, .rail-titlebar')) return
      event.preventDefault()
      const action = event.detail === 2 ? 'toggle' : 'drag'
      void bridge?.invoke('triai_window', {action}).catch(diagnose)
    }
    header.addEventListener('mousedown', press)
    return () => header.removeEventListener('mousedown', press)
  }, [bridge])

  if (!bridge) return null
  const run = (action: Action) => { void bridge.invoke('triai_window', {action}).catch(diagnose) }
  const close = <Button type="button" data-window="close" title="关闭" aria-label="关闭窗口"
    onClick={() => {
      let minimize=false
      try {minimize=localStorage.getItem('triai:keep-service')==='on'} catch { /* default to close */ }
      run(minimize?'minimize':'close')
    }}><X aria-hidden="true"/></Button>
  const minimize = <Button type="button" data-window="minimize" title="最小化" aria-label="最小化窗口"
    onClick={() => run('minimize')}><Minus aria-hidden="true"/></Button>

  return <>
    <div ref={controls} className="window-controls" data-platform={mac ? 'mac' : 'other'}
      role="group" aria-label="窗口控制">
      {mac && close}
      {minimize}
      {mac ? <Button type="button" data-window="fullscreen" title="切换全屏" aria-label="切换全屏"
        onClick={event => run(event.altKey ? 'toggle' : 'fullscreen')}><Maximize2 aria-hidden="true"/></Button>
        : <Button type="button" data-window="toggle" title="最大化或还原" aria-label="最大化或还原窗口"
          onClick={() => run('toggle')}><Square aria-hidden="true"/></Button>}
      {!mac && close}
    </div>
    <span className="window-drag-space" aria-hidden="true"/>
  </>
}
