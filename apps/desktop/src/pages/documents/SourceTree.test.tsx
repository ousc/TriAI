import { act, cleanup, fireEvent, render, screen } from '@testing-library/react'
import { afterEach, expect, it, vi } from 'vitest'
import { createFolders, SourceTree } from './SourceTree'

afterEach(cleanup)

it('keeps the mounted rows bounded and never renders the document when opening a large folder', () => {
  const folders = createFolders()
  const paths = Array.from({length: 4248}, (_, i) => 'src/' + String(i).padStart(4, '0') + '.cpp')
  const pick = vi.fn()
  const persist = vi.fn()
  let renders = 0
  function Document() {
    renders++
    return <div><SourceTree description="files" paths={paths} current={paths[4247]}
      folders={folders} search="" pick={pick} persist={persist}/></div>
  }
  const {container} = render(<Document/>)
  const pane = container.firstElementChild as HTMLElement
  Object.defineProperty(pane, 'clientHeight', {value: 520})
  const root = screen.getByRole('treeitem', {name:'src'})
  fireEvent.click(root)
  expect(renders).toBe(1)
  expect(persist).toHaveBeenCalledWith(['src'])
  expect(container.querySelectorAll('[data-row]').length).toBeLessThanOrEqual(52)
  fireEvent.keyDown(root, {key:'End'})
  const last = screen.getByRole('treeitem', {name:'4247.cpp'})
  expect(document.activeElement).toBe(last)
  expect(last.getAttribute('aria-selected')).toBe('true')
  expect(last.getAttribute('aria-posinset')).toBe('4248')
  fireEvent.keyDown(last, {key:'Enter'})
  expect(pick).toHaveBeenCalledWith(paths[4247])
  fireEvent.keyDown(last, {key:'ArrowLeft'})
  expect(document.activeElement?.getAttribute('aria-label')).toBe('src')
  fireEvent.keyDown(document.activeElement!, {key:'ArrowLeft'})
  expect(screen.getAllByRole('treeitem')).toHaveLength(1)
  expect(persist).toHaveBeenLastCalledWith([])
  expect(renders).toBe(1)
})

it('restores paths across search and external navigation and preserves complete names', () => {
  const folders = createFolders()
  const props = {paths:['src/a/long-filename.cpp','src/b/util.cpp'], current:'', description:'files', folders, pick:vi.fn()}
  const {rerender} = render(<SourceTree {...props} search="LONG"/>)
  expect(screen.getByRole('treeitem',{name:'long-filename.cpp'}).getAttribute('aria-level')).toBe('3')
  expect(screen.queryByRole('treeitem',{name:'util.cpp'})).toBeNull()
  rerender(<SourceTree {...props} search=""/>)
  expect(screen.getAllByRole('treeitem')).toHaveLength(1)
  act(()=>folders.set(new Set(['src','src/b'])))
  fireEvent.click(screen.getByRole('treeitem',{name:'util.cpp'}))
  expect(props.pick).toHaveBeenCalledWith('src/b/util.cpp')
})
