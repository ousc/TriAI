({ packaged, protocol, workspace, generation, repository, sourceEnabled, directoryEnabled, publications, positionEnabled, callEnabled, desktopStore }) => {
  if (window.top !== window || !workspace?.trim() || !generation?.trim()) return
  const url = new URL(window.location.href)
  const allowed = packaged
    ? ['tauri://localhost', 'http://tauri.localhost', 'https://tauri.localhost']
    : ['http://127.0.0.1:5173']
  const root = url.protocol === 'tauri:' && url.pathname === ''
  if (!allowed.includes(url.protocol + '//' + url.host) || url.username || url.password ||
      url.href.split('#')[0].includes('?') || !(root || ['/', '/index.html'].includes(url.pathname))) return

  const listeners = new Set()
  const positionListeners = new Set()
  let positionEpoch = 0
  let revoked = false
  function subscribePositionReset(listener) {
    if (!revoked && typeof listener === 'function') positionListeners.add(listener)
    return () => { positionListeners.delete(listener) }
  }
  function resetPositions() {
    if (!hasExcerpt || revoked) return
    positionEpoch++
    for (const listener of [...positionListeners]) {
      if (!positionListeners.has(listener)) continue
      try { listener() } catch { /* one consumer cannot block another */ }
    }
  }
  function revoke() {
    if (revoked) return
    revoked = true
    positionListeners.clear()
    for (const listener of [...listeners]) {
      try { listener('revoked') } catch { /* do not disclose subscriber errors */ }
    }
    listeners.clear()
  }
  const denied = code => code === 'UNAUTHORIZED' || code === 'FORBIDDEN'
  async function dispatch(invoke) {
    if (revoked) throw new Error('FORBIDDEN')
    let response
    try {
      response = await invoke()
    } catch (code) {
      if (denied(code)) revoke()
      if (code === 'UNAVAILABLE') resetPositions()
      throw new Error(revoked ? 'FORBIDDEN' : 'UNAVAILABLE')
    }
    if (denied(response?.error)) revoke()
    if (revoked) throw new Error('FORBIDDEN')
    return response
  }
  // Only the native launch grant selects a subject schema. Never infer the
  // relation from request fields or fall back to the repository manager.
  const reader = packaged === true && repository == null
  const positions = reader && positionEnabled === true && (callEnabled === undefined || callEnabled === false)
  const calls = reader && callEnabled === true && positionEnabled === false
  const hasExcerpt = positions || calls
  const identifiers = calls ? ['target','site','callee'] : ['file','entity']
  const fields = ['workspace','release',...identifiers,'honey_id']
  // Read only own JSON fields and pin their values once across the IPC await.
  function exactFields(value, keys) {
    try {
      if (!value || typeof value !== 'object' || Array.isArray(value) ||
          Reflect.ownKeys(value).length !== keys.length) return
      const copy = {}
      for (const key of keys) {
        const field = Object.getOwnPropertyDescriptor(value,key)
        if (!field?.enumerable || !Object.hasOwn(field,'value')) return
        copy[key] = field.value
      }
      return Object.freeze(copy)
    } catch { return undefined }
  }
  const decimal = value => typeof value === 'string' && /^(?:0|[1-9][0-9]{0,127})$/.test(value)
  let pendingEpoch
  if (hasExcerpt) window.addEventListener?.('pagehide', revoke, {once:true})
  async function readExcerpt(...args) {
    if (revoked) throw new Error('FORBIDDEN')
    if (pendingEpoch === positionEpoch) throw new Error('BUSY')
    const subject = args.length === 1 && exactFields(args[0],fields)
    if (!subject) throw new Error('BAD_FRAME')
    const {release,honey_id} = subject
    if (subject.workspace !== workspace || typeof release !== 'string' || !release.trim() ||
        /[\p{Cc}\p{Cs}]/u.test(release) || !identifiers.every(key => decimal(subject[key])) ||
        typeof honey_id !== 'string' || !/^[a-f0-9]{64}$/.test(honey_id) ||
        new TextEncoder().encode(JSON.stringify(subject)).length >= 4096) throw new Error('BAD_FRAME')
    const epoch = positionEpoch
    pendingEpoch = epoch
    let reply
    try {
      reply = await window.__TAURI_INTERNALS__.invoke('triai_position_source', {subject})
    } catch (code) {
      if (code === 'UNAUTHORIZED') revoke()
      if (revoked) throw new Error('FORBIDDEN')
      if (epoch !== positionEpoch) throw new Error('UNAVAILABLE')
      if (code === 'FORBIDDEN') throw new Error('FORBIDDEN')
      if (code === 'UNAVAILABLE') resetPositions()
      throw new Error(['BAD_SOURCE','BAD_FRAME','BUSY'].includes(code) ? code : 'UNAVAILABLE')
    } finally {
      if (pendingEpoch === epoch) pendingEpoch = undefined
    }
    if (revoked) throw new Error('FORBIDDEN')
    if (epoch !== positionEpoch) throw new Error('UNAVAILABLE')
    const received = exactFields(reply,[...fields,'offset','chunk'])
    if (!received || fields.some(key => received[key] !== subject[key])) {
      throw new Error('BAD_FRAME')
    }
    const {offset,chunk} = received
    if (!decimal(offset) || offset.length > 20 || typeof chunk !== 'string' ||
        !chunk.length || chunk.length > 87384) throw new Error('BAD_FRAME')
    try {
      const raw = atob(chunk)
      if (btoa(raw) !== chunk || !raw.length || raw.length > 65536 ||
          BigInt(offset) + BigInt(raw.length) > BigInt(Number.MAX_SAFE_INTEGER)) throw new Error()
      new TextDecoder('utf-8',{fatal:true}).decode(Uint8Array.from(raw, c => c.charCodeAt(0)))
    } catch {
      throw new Error('BAD_FRAME')
    }
    return {...subject,offset,chunk}
  }
  Object.defineProperty(window, 'triAI', { value: Object.freeze({
    protocol, workspace, generation,
    ...(packaged && reader && desktopStore === true ? {desktopStore:true} : {}),
    ...(positions ? {positionSource:readExcerpt,subscribePositionReset} : {}),
    ...(calls ? {callSource:readExcerpt,subscribePositionReset} : {}),
    send: frame => dispatch(() => window.__TAURI_INTERNALS__.invoke('triai_read', {frame})),
    cancel: id => dispatch(() => window.__TAURI_INTERNALS__.invoke('triai_cancel', {id})),
    subscribe(listener) {
      if (revoked) listener('revoked')
      else listeners.add(listener)
      return () => listeners.delete(listener)
    }
  }) })

  // Management is an independent, non-renewable capability. Losing the
  // reader also retires it, but losing the port leaves the reader usable.
  if (!packaged || typeof repository !== 'string' || !repository.trim()) return
  const observers = new Set()
  let closed = false
  function retire() {
    if (closed) return
    closed = true
    for (const fn of [...observers]) {
      try { fn('revoked') } catch { /* no diagnostic payloads */ }
    }
    observers.clear()
  }
  listeners.add(retire)
  window.addEventListener?.('triai:repositories-retired', retire, {once:true})
  if (publications === true) window.addEventListener?.('pagehide', retire, {once:true})
  // Paths name archived entries only. The native boundary rechecks the
  // complete request and returned page, even for direct invoke calls.
  function directoryFrame(frame) {
    const {release,path,cursor}=frame.args
    if (frame.op!=='list_directory' || !/^directory-[1-9][0-9]{0,117}$/.test(frame.id) ||
        Object.keys(frame).length!==3 || Object.keys(frame.args).length!==5 ||
        typeof release!=='string' || !release.trim() || /[\p{Cc}\p{Cs}]/u.test(release) ||
        (cursor!==null && (typeof cursor!=='string' || !/^[a-f0-9]{64}$/.test(cursor))) ||
        typeof path!=='string' || path.length>4096 || /[\\:\p{Cc}\p{Cs}]/u.test(path)) return false
    if (!path) return true
    const encoder=new TextEncoder()
    return encoder.encode(path).length<=4096 && path.split('/').every(name=>
      name && name!=='.' && name!=='..' && encoder.encode(name).length<=255)
  }
  // Publications are pinned to the workspace. This channel never accepts a
  // repository field, an implicit release, or a caller-selected command.
  const releaseId = value => typeof value==='string' && !!value.trim() && !/[\p{Cc}\p{Cs}]/u.test(value)
  const hexId = value => typeof value==='string' && /^[a-f0-9]{64}$/.test(value)
  function publicationFrame(input) {
    const frame=exactFields(input,['id','op','args'])
    if (!frame || typeof frame.id!=='string' || !/^publication-[1-9][0-9]{0,115}$/.test(frame.id)) return
    let args
    if (frame.op==='overview' || frame.op==='symbol') {
      const keys=frame.op==='symbol'?['workspace','release','symbol']:['workspace','release']
      args=exactFields(frame.args,keys)
      if (!args || !releaseId(args.release)) return
      if (frame.op==='symbol' && !decimal(args.symbol)) return
    } else if (frame.op==='review_decide') {
      args=exactFields(frame.args,['workspace','release','revision','decision'])
      if (!args || !releaseId(args.release) || !releaseId(args.revision) ||
          typeof args.decision!=='string' || !/^[a-f0-9]{64}:(?:confirm|reject)$/.test(args.decision)) return
    } else if (frame.op==='history' || frame.op==='compare' || frame.op==='review_queue') {
      const keys=frame.op==='compare'?['workspace','release','other_release']:
        frame.op==='review_queue'?['workspace','release']:['workspace']
      args=exactFields(frame.args,keys)
      if (!args) {
        args=exactFields(frame.args,[...keys,'cursor'])
        if (!args || !hexId(args.cursor)) return
      }
      if (frame.op!=='history' && !releaseId(args.release)) return
      if (frame.op==='compare' && !releaseId(args.other_release)) return
    } else return
    if (args.workspace!==workspace) return
    return Object.freeze({id:frame.id,op:frame.op,args})
  }
  function publicationReply(frame,input) {
    const reply=exactFields(input,['id','result']) ?? exactFields(input,['id','error'])
    if (!reply || reply.id!==frame.id) return
    if (Object.hasOwn(reply,'error')) return typeof reply.error==='string' ? reply : undefined
    if (frame.op==='review_decide') {
      const result=exactFields(reply.result,['job_id'])
      if (!result || !hexId(result.job_id)) return
      return {id:frame.id,result}
    }
    if (frame.op==='review_queue') {
      const result=exactFields(reply.result,['release','candidates','next_cursor'])
      if (!result || result.release!==frame.args.release ||
          !Array.isArray(result.candidates) || !result.candidates.every(item=>typeof item==='string') ||
          (result.next_cursor!==null && !hexId(result.next_cursor))) return
      return {id:frame.id,result}
    }
    if (frame.op==='symbol') {
      const result=exactFields(reply.result,['release','label','location'])
      if (!result || result.release!==frame.args.release ||
          typeof result.label!=='string' || typeof result.location!=='string') return
      return {id:frame.id,result}
    }
    if (frame.op==='compare') {
      const result=exactFields(reply.result,['release','other_release','differences','next_cursor'])
      if (!result || result.release!==frame.args.release || result.other_release!==frame.args.other_release ||
          !Array.isArray(result.differences) || !result.differences.every(item=>typeof item==='string') ||
          (result.next_cursor!==null && !hexId(result.next_cursor))) return
      return {id:frame.id,result}
    }
    return reply
  }
  async function manage(frame, channel) {
      if (closed || revoked) throw new Error('FORBIDDEN')
      if (channel === 'publication') {
        frame = publicationFrame(frame)
        if (publications !== true || !frame) throw new Error('BAD_FRAME')
      } else if (channel === 'directory') {
        const request=exactFields(frame,['id','op','args'])
        const args=exactFields(request?.args,['workspace','repository','release','path','cursor'])
        if (directoryEnabled !== true || !request || typeof request.id!=='string' ||
            !args || args.workspace!==workspace || args.repository!==repository) throw new Error('BAD_FRAME')
        frame=Object.freeze({...request,args})
        if (!directoryFrame(frame)) throw new Error('BAD_FRAME')
      } else if (channel === 'source') {
        const request=exactFields(frame,['id','op','args'])
        const args=exactFields(request?.args,['workspace','repository','release','honey_id','args'])
        if (sourceEnabled !== true || request?.op !== 'call_source' || typeof request.id!=='string' ||
            !/^source-[1-9][0-9]{0,120}$/.test(request.id) || !args ||
            args.workspace!==workspace || args.repository!==repository ||
            !Array.isArray(args.args) || args.args.length!==3) throw new Error('BAD_FRAME')
        frame=Object.freeze({...request,args:Object.freeze({...args,args:Object.freeze([...args.args])})})
      } else if (frame?.args?.workspace !== workspace || frame.args.repository !== repository ||
          typeof frame.id !== 'string') {
        throw new Error('BAD_FRAME')
      } else if (channel === 'task') {
        if (!/^task-[1-9][0-9]{0,122}$/.test(frame.id) ||
            !['jobs','job_events','job_cancel','job_retry'].includes(frame.op)) throw new Error('BAD_FRAME')
      } else if (frame.op !== 'repository_sync' || !/^sync-[1-9][0-9]{0,122}$/.test(frame.id)) {
        throw new Error('BAD_FRAME')
      }
      let reply
      try {
        reply = channel === 'publication'
          ? await window.__TAURI_INTERNALS__.invoke('triai_publication', {frame})
          : channel === 'directory'
          ? await window.__TAURI_INTERNALS__.invoke('triai_repository_directory', {frame})
          : channel === 'source'
          ? await window.__TAURI_INTERNALS__.invoke('triai_repository_source', {frame})
          : channel === 'task'
          ? await window.__TAURI_INTERNALS__.invoke('triai_repository_task', {frame})
          : await window.__TAURI_INTERNALS__.invoke('triai_repository_sync', {frame})
      } catch (code) {
        if (closed || revoked) throw new Error('FORBIDDEN')
        if (code === 'BUSY' || (code === 'BAD_FRAME' && channel !== 'source')) return {id: frame.id, error: code}
        if (code === 'NO_RELEASE' && (channel === 'publication' || channel === 'directory'))
          return {id:frame.id,error:code}
        retire()
        throw new Error(denied(code) ? 'FORBIDDEN' : 'UNAVAILABLE')
      }
      // Only a matched business refusal can leave the other capabilities live.
      // A rejected invoke, invalid reply or lost grant still retires the port.
      if (closed || revoked) throw new Error('FORBIDDEN')
      if (channel === 'source') {
        const failure=exactFields(reply,['id','error'])
        if (failure?.id===frame.id && ['NO_RELEASE','BAD_SOURCE','BUSY'].includes(failure.error)) return failure
        const success=exactFields(reply,['id','result'])
        if (success?.id===frame.id) return success
        retire()
        throw new Error(denied(failure?.error) ? 'FORBIDDEN' : 'BAD_FRAME')
      }
      const scopedRead=channel==='directory' || (channel==='publication' && frame.op==='review_queue')
      if (scopedRead && reply?.error==='FORBIDDEN') {
        const refusal=exactFields(reply,['id','error'])
        if (refusal?.id===frame.id && refusal.error==='FORBIDDEN') return refusal
        retire()
        throw new Error('BAD_FRAME')
      }
      if (denied(reply?.error)) {
        retire()
        throw new Error('FORBIDDEN')
      }
      if (channel === 'publication') {
        reply = publicationReply(frame,reply)
      }
      if (reply?.id !== frame.id) {
        retire()
        throw new Error('BAD_FRAME')
      }
      return reply
  }
  Object.defineProperty(window, 'triAIRepositories', { value: Object.freeze({
    protocol, workspace, generation, repositories: Object.freeze([repository]),
    send: frame => manage(frame, 'sync'),
    task: frame => manage(frame, 'task'),
    ...(packaged === true && publications === true ? {publication: frame => manage(frame, 'publication')} : {}),
    ...(sourceEnabled === true ? {source: frame => manage(frame, 'source')} : {}),
    ...(directoryEnabled === true ? {directory: frame => manage(frame, 'directory')} : {}),
    subscribe(fn) {
      if (closed) fn('revoked')
      else observers.add(fn)
      return () => observers.delete(fn)
    }
  }) })
}
