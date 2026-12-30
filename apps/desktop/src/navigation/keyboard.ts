import { useEffect, useLayoutEffect, useRef, type MouseEvent } from 'react'

export const shortcuts = {
  search: '/',
  cancel: 'Escape',
  forward: 'ArrowDown',
  backward: 'ArrowUp',
  collapse: 'ArrowLeft',
  expand: 'ArrowRight',
  view: (index: number, platform = navigator.platform) =>
    /Mac|iPhone|iPad/.test(platform) ? '⌥ ' + (index + 1) : 'Alt+' + (index + 1),
}

export function composing(event: KeyboardEvent) {
  // Some WebViews report keyCode 229 on the final key of an IME composition.
  return event.isComposing || event.keyCode === 229
}

function editing(target: EventTarget | null) {
  return target instanceof Element &&
    !!target.closest('input, textarea, select, [role=textbox], [contenteditable]:not([contenteditable=false])')
}

type Actions = {
  openView?: (index: number) => void
  count?: number
  search?: () => void
  dismiss?: () => void
}

export function useShortcuts({ openView, count = 0, search, dismiss }: Actions) {
  useEffect(() => {
    function onKey(event: KeyboardEvent) {
      if (event.defaultPrevented || composing(event) || event.ctrlKey || event.metaKey || event.shiftKey) return
      if (dismiss) {
        if (event.key === shortcuts.cancel && !event.altKey) {
          event.preventDefault()
          dismiss()
        }
        return
      }
      if (editing(event.target) || editing(document.activeElement)) return
      if (!event.altKey && event.key === shortcuts.search && search) {
        event.preventDefault()
        search()
      }
      if (event.altKey && /^Digit[1-9]$/.test(event.code) && openView) {
        const index = Number(event.code.slice(-1)) - 1
        if (index < count) {
          event.preventDefault()
          openView(index)
        }
      }
    }
    window.addEventListener('keydown', onKey)
    return () => window.removeEventListener('keydown', onKey)
  }, [openView, count, search, dismiss])
}

export function useDialogFocus(open: boolean) {
  // Radix manages the focus trap. The opener may disappear on workspace removal.
  const fallback = useRef<HTMLButtonElement>(null)
  const trigger = useRef<HTMLButtonElement | null>(null)
  useLayoutEffect(() => {
    if (open) return
    if (trigger.current) {
      const previous = trigger.current
      trigger.current = null
      const target = previous.isConnected && !previous.disabled ? previous : fallback.current
      target?.focus()
    }
  }, [open])
  function remember(event: MouseEvent<HTMLButtonElement>) {
    trigger.current = event.currentTarget
  }
  return { fallback, remember }
}
