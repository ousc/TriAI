import { fireEvent, within } from '@testing-library/react'
import { afterAll, beforeAll } from 'vitest'

// jsdom has neither layout observers nor scrolling. Keep these stubs local
// to suites that open a real Radix listbox.
const scroll = Object.getOwnPropertyDescriptor(HTMLElement.prototype, 'scrollIntoView')
const resize = Object.getOwnPropertyDescriptor(globalThis, 'ResizeObserver')
beforeAll(() => {
  if (!scroll) Object.defineProperty(HTMLElement.prototype, 'scrollIntoView', {
    configurable: true, value() {},
  })
  if (!resize) Object.defineProperty(globalThis, 'ResizeObserver', {
    configurable: true, value: class { observe() {} unobserve() {} disconnect() {} },
  })
})
afterAll(() => {
  if (!scroll) Reflect.deleteProperty(HTMLElement.prototype, 'scrollIntoView')
  if (!resize) Reflect.deleteProperty(globalThis, 'ResizeObserver')
})

export function selectChoice(trigger: HTMLElement, value: string) {
  fireEvent.click(trigger)
  const menu = document.getElementById(trigger.getAttribute('aria-controls') ?? '')
  if (menu?.getAttribute('role') !== 'listbox') throw new Error('选择器未展开')
  const item = within(menu).getAllByRole('option').find(row => row.dataset.value === value)
  if (!item || item.hasAttribute('data-disabled')) throw new Error('选项不可用')
  fireEvent.click(item)
}
