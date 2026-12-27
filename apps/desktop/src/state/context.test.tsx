import { act, render } from '@testing-library/react'
import { expect,it } from 'vitest'
import { createFixture } from '../api/fixture'
import { versions } from '../sample'
import { createSession, useReading } from './context'
import { routeHref, parseRoute } from '../navigation/routes'

it('pins two readers, resets pages and rejects stale callbacks after a switch',async () => {
  const service = createFixture()
  const session = createSession(service)
  const workspace = 'fixture'
  session.authorize(workspace,'g1')
  const left = await session.open('left',{workspace})
  session.update('left',left,{selection:'2', cursor:'next'})
  service.setHead(versions[1].commit)
  const right = await session.open('right',{workspace})
  expect(left.release).not.toBe(right.release)
  expect(session.snapshot('left')?.cursor).toBe('next')
  const next = await session.open('left',right)
  expect(session.snapshot('left')).toEqual({lease:next})
  expect(session.update('left',left,{source:'stale'})).toBe(false)
  session.authorize(workspace,'g2')
  expect(right.signal.aborted && next.signal.aborted).toBe(true)
  expect(session.snapshot('right')).toBeNull()
})
it('drops source on revocation and blocks reopening from an old link',async () => {
  const session = createSession(createFixture())
  session.authorize('fixture','g1')
  const lease = await session.open('tab',{workspace:'fixture'})
  const href = routeHref({page:'knowledge', context:lease})
  session.update('tab',lease,{source:'sensitive source'})
  function Pane() { return <pre>{useReading(session,'tab')?.source}</pre> }
  const view = render(<Pane />)
  expect(view.container.textContent).toBe('sensitive source')
  act(() => session.revoke('fixture'))
  expect(view.container.textContent).toBe('')
  expect(href).not.toContain('sensitive')
  await expect(session.open('tab',parseRoute(href)!.context!)).rejects.toThrow('FORBIDDEN')
  expect(session.snapshot('tab')).toBeNull()
  view.unmount()
})
it('cancels in-flight authorization checks and isolates invalid fixture responses',async () => {
  const session = createSession(createFixture({delay:10000}))
  session.authorize('fixture','1')
  const pending = session.open('tab',{workspace:'fixture'})
  session.revoke('fixture')
  await expect(pending).rejects.toThrow('CANCELLED')
  const broken = createSession(createFixture({respond:()=>({})}))
  broken.authorize('fixture','2')
  await expect(broken.open('tab',{workspace:'fixture'})).rejects.toThrow('BAD_FRAME')
  expect(broken.snapshot('tab')).toBeNull()
  expect(session.snapshot('tab')).toBeNull()
})
