import { useSyncExternalStore } from 'react'
import { ServiceError, type Release, type Service } from '../api/contracts'

export type Lease = Readonly<Release & { generation: string, signal: AbortSignal }>
export type Reading = Readonly<{ lease: Lease, selection?: string, cursor?: string, source?: string }>
type Reader = { state: Reading | null, controller: AbortController, workspace: string }

// One session per authenticated connection, never module-global. A reader is a
// page or pane, not a release. Independent readers may pin different releases.
export function createSession(service: Service) {
  const grants = new Map<string, string>()
  const readers = new Map<string, Reader>()
  const listeners = new Set<() => void>()
  const publish = () => { for (const listener of listeners) listener() }
  function close(pane: string) {
    const reader = readers.get(pane)
    if (!reader) return
    readers.delete(pane)
    reader.controller.abort()
    publish()
  }
  function revoke(workspace: string) {
    grants.delete(workspace)
    for (const [pane, reader] of readers) if (reader.workspace === workspace) close(pane)
  }
  return {
    subscribe(listener: () => void) {
      listeners.add(listener)
      return () => { listeners.delete(listener) }
    },
    snapshot(pane: string) { return readers.get(pane)?.state ?? null },
    // Called by the host on grant changes. Navigation never supplies a grant.
    authorize(workspace: string, generation: string) {
      if (!workspace || !generation) throw new ServiceError('FORBIDDEN')
      if (grants.get(workspace) !== generation) {
        revoke(workspace)
        grants.set(workspace, generation)
      }
    },
    revoke, close,
    dispose() {
      grants.clear()
      for (const pane of readers.keys()) close(pane)
      listeners.clear()
    },
    async open(pane: string, {workspace, release}: Partial<Release> & Pick<Release,'workspace'>) {
      close(pane)
      const generation = grants.get(workspace)
      if (!generation) throw new ServiceError('FORBIDDEN')
      const controller = new AbortController()
      const {signal} = controller
      const reader: Reader = {workspace, controller, state:null}
      readers.set(pane, reader)
      try {
        const request = release === undefined ? {workspace} : {workspace,release}
        const context = await service.call('context', request, signal)
        if (readers.get(pane) !== reader || signal.aborted) throw new ServiceError('CANCELLED')
        const lease = Object.freeze({workspace, release:context.release, generation, signal})
        reader.state = Object.freeze({lease})
        publish()
        return lease
      } catch (error) {
        if (readers.get(pane) === reader) close(pane)
        throw error
      }
    },
    // Lease identity rejects late responses even after reopening the same release.
    update(pane: string, lease: Lease, patch: Partial<Omit<Reading,'lease'>>) {
      const reader = readers.get(pane)
      if (lease.signal.aborted || reader?.state?.lease !== lease) return false
      reader.state = Object.freeze({...reader.state, ...patch, lease})
      publish()
      return true
    }
  }
}
export type Session = ReturnType<typeof createSession>
export function useReading(session: Session, pane: string) {
  return useSyncExternalStore(session.subscribe, () => session.snapshot(pane))
}
